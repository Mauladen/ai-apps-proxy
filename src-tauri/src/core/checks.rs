//! Проверка прокси (`check_proxy`): рукопожатие с прокси, IP и страна, четыре сервиса.
//!
//! Оригинал (src/checks.rs): тело команды 0x100213164, проверка 0x100213778,
//! HTTP-клиент 0x100216f54, GET-текст 0x10021a7c0.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use crate::model::{Check, Link, Proxy, ProxyProtocol, Report};

use super::proxy;

/// Таймаут подключения к прокси.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Таймаут ответа прокси на пробный запрос.
const READ_TIMEOUT: Duration = Duration::from_secs(12);
/// Таймаут каждого HTTP-запроса.
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// Имя программы в заголовке User-Agent (в оригинале — `Mozilla/5.0 (VelsProxy)`).
const USER_AGENT: &str = "Mozilla/5.0 (AIAppsProxy)";

const PROBE: &str = "CONNECT api.ipify.org:443 HTTP/1.1\r\nHost: api.ipify.org:443\r\n";
const IP_URL: &str = "https://api.ipify.org";
const COUNTRY_URL: &str = "https://ipinfo.io/country";
const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const CLAUDE_AI_URL: &str = "https://claude.ai/";
const OPENAI_URL: &str = "https://api.openai.com/v1/models";
const GOOGLE_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";

/// Страны, где Google не обслуживает Antigravity (таблица 0x100396d60).
const GOOGLE_BLOCKED: [&str; 9] = ["RU", "BY", "CN", "HK", "MO", "IR", "KP", "SY", "CU"];

/// Разрешение буфера для чтения ответа рукопожатия.
const PROBE_BUFFER: usize = 512;
/// Сколько тела ответа достаточно для поиска региональной блокировки OpenAI.
const OPENAI_BODY_LIMIT: usize = 16 * 1024;

struct Handshake {
    link: Link,
    note: String,
}

/// Подключается к прокси и читает первую строку ответа на пробный `CONNECT`.
fn handshake(saved: &Proxy) -> Handshake {
    if saved.protocol == ProxyProtocol::Socks5 {
        return match super::relay::socks5_connect(saved, "api.ipify.org", 443, CONNECT_TIMEOUT) {
            Ok(_) => Handshake {
                link: Link::Ok,
                note: String::new(),
            },
            Err(err) => Handshake {
                link: match err.kind {
                    super::relay::SocksErrorKind::Auth => Link::Auth,
                    super::relay::SocksErrorKind::Refused => Link::Refused,
                    super::relay::SocksErrorKind::Unreachable => Link::Unreachable,
                },
                note: err.note,
            },
        };
    }
    let fail = |note: String| Handshake {
        link: Link::Unreachable,
        note,
    };
    let address = format!("{}:{}", saved.host, saved.port);
    let mut stream = match super::relay::connect_with_timeout(&saved.host, saved.port, CONNECT_TIMEOUT) {
        Ok(stream) => stream,
        Err(_) => return fail(format!("Не удалось подключиться к {address}")),
    };

    // Авторизация добавляется, только если логин задан; затем пустая строка.
    let mut request = PROBE.to_owned();
    if let Some(header) = proxy::auth_header(saved) {
        request.push_str(&format!("Proxy-Authorization: {header}\r\n"));
    }
    request.push_str("\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return fail("Прокси закрыл соединение".into());
    }

    // Один прием в буфер 512 байт, таймаут — от конца записи.
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let mut buffer = [0u8; PROBE_BUFFER];
    let received = match stream.read(&mut buffer) {
        Ok(size) if size > 0 => &buffer[..size],
        Ok(_) => return fail("Прокси не ответил".into()),
        Err(err) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
            return fail("Прокси не ответил".into())
        }
        Err(_) => return fail("Прокси закрыл соединение".into()),
    };
    let text = String::from_utf8_lossy(received);
    let line = text.split('\n').next().unwrap_or("");
    let first = line.trim();
    let status = first.split_whitespace().nth(1);
    match status {
        Some("200") => Handshake {
            link: Link::Ok,
            note: String::new(),
        },
        Some("407") => Handshake {
            link: Link::Auth,
            note: "Прокси не принял логин или пароль".into(),
        },
        _ => Handshake {
            link: Link::Refused,
            note: format!("Прокси отказал: {first}"),
        },
    }
}

/// HTTP-клиент: запросы идут через сохранённый прокси.
fn client(saved: &Proxy) -> Option<ureq::Agent> {
    let proxy = ureq::Proxy::new(&proxy::url(saved)).ok()?;
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::config::Config::builder()
        .proxy(Some(proxy))
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(HTTP_TIMEOUT))
        .user_agent(USER_AGENT)
        .build()
        .new_agent()
        .into()
}

struct Reply {
    status: u16,
    location: Option<String>,
    body: String,
}

/// GET через клиент; `false` — ошибка запроса (нет связи, таймаут, TLS).
/// Тело читается только если оно нужно (`body_limit`), и не больше указанного размера.
fn get(agent: &ureq::Agent, url: &str, follow_redirects: bool, body_limit: Option<usize>) -> Result<Reply, ()> {
    let mut request = agent.get(url);
    if !follow_redirects {
        // Для claude.ai нужен заголовок location первого ответа.
        request = request
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build();
    }
    let mut response = request.call().map_err(|_| ())?;
    let status = response.status().as_u16();
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = match body_limit {
        None => String::new(),
        Some(limit) => {
            let mut reader = response.body_mut().as_reader().take(limit as u64);
            let mut bytes = Vec::new();
            let _ = reader.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        }
    };
    Ok(Reply { status, location, body })
}

/// POST с телом `{}` и типом JSON.
fn post_json(agent: &ureq::Agent, url: &str) -> Result<Reply, ()> {
    let response = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send("{}")
        .map_err(|_| ())?;
    let status = response.status().as_u16();
    Ok(Reply {
        status,
        location: None,
        body: String::new(),
    })
}

fn two_xx(status: u16) -> bool {
    (200..300).contains(&status)
}

/// Текст IP: 2xx, обрезан; пусто, если в тексте пробел или `<`.
fn fetch_ip(agent: &ureq::Agent) -> String {
    let Ok(reply) = get(agent, IP_URL, true, Some(256)) else {
        return String::new();
    };
    if !two_xx(reply.status) {
        return String::new();
    }
    let text = reply.body.trim();
    if text.contains(' ') || text.contains('<') {
        String::new()
    } else {
        text.to_owned()
    }
}

/// Код страны: 2xx, ровно две заглавные латинские буквы.
fn fetch_country(agent: &ureq::Agent) -> String {
    let Ok(reply) = get(agent, COUNTRY_URL, true, Some(64)) else {
        return String::new();
    };
    let text = reply.body.trim();
    if two_xx(reply.status) && text.len() == 2 && text.chars().all(|c| c.is_ascii_uppercase()) {
        text.to_owned()
    } else {
        String::new()
    }
}

fn check_anthropic(agent: &ureq::Agent) -> Check {
    match get(agent, ANTHROPIC_URL, true, None) {
        // Любой ответ сервиса означает, что он доступен.
        Ok(reply) => Check::ok(reply.status),
        Err(()) => Check::unreachable("Через прокси до api.anthropic.com не достучаться"),
    }
}

fn check_claude_ai(agent: &ureq::Agent) -> Check {
    let Ok(reply) = get(agent, CLAUDE_AI_URL, false, None) else {
        return Check::unreachable("Через прокси до claude.ai не достучаться");
    };
    // Заголовок годится, только если все его байты — таб или видимый ASCII.
    let location = reply.location.filter(|value| value.bytes().all(|b| b == b'\t' || (0x20..=0x7e).contains(&b)));
    let mut check = match &location {
        Some(value) if value.contains("unavailable-in-region") => {
            return Check::region(reply.status, "claude.ai не обслуживает страну этого IP");
        }
        _ => Check::ok(reply.status),
    };
    check.note = location;
    check
}

fn check_openai(agent: &ureq::Agent) -> Check {
    let Ok(reply) = get(agent, OPENAI_URL, true, Some(OPENAI_BODY_LIMIT)) else {
        return Check::unreachable("Через прокси до api.openai.com не достучаться");
    };
    let body = reply.body.trim();
    let blocked = body.contains("unsupported_country") || body.contains("Country, region, or territory not supported");
    if blocked || reply.status == 403 {
        Check::region(reply.status, "OpenAI не обслуживает страну этого IP")
    } else {
        Check::ok(reply.status)
    }
}

fn check_google(agent: &ureq::Agent, country: &str) -> Check {
    let Ok(reply) = post_json(agent, GOOGLE_URL) else {
        return Check::unreachable("Через прокси до Google не достучаться");
    };
    if GOOGLE_BLOCKED.contains(&country) {
        Check::region(reply.status, format!("Google не обслуживает Antigravity в стране {country}"))
    } else {
        Check::ok(reply.status)
    }
}

/// Проверка сохранённого прокси.
pub fn run(saved: &Proxy) -> Report {
    let started = Instant::now();
    let handshake = handshake(saved);
    let latency_ms = (handshake.link == Link::Ok)
        .then(|| started.elapsed().as_millis().min(u32::MAX as u128) as u32);
    if handshake.link != Link::Ok {
        return Report::failed(handshake.link, handshake.note);
    }
    let Some(agent) = client(saved) else {
        return Report {
            link: Link::Ok,
            link_note: "Не удалось подготовить проверку".into(),
            latency_ms,
            ..Report::failed(Link::Ok, String::new())
        };
    };

    // IP и страна — параллельно.
    let (ip, country) = std::thread::scope(|scope| {
        let ip = scope.spawn(|| fetch_ip(&agent));
        let country = scope.spawn(|| fetch_country(&agent));
        (ip.join().unwrap_or_default(), country.join().unwrap_or_default())
    });

    // Четыре проверки — параллельно, после страны.
    let (anthropic, claude_ai, openai, google) = std::thread::scope(|scope| {
        let anthropic = scope.spawn(|| check_anthropic(&agent));
        let claude_ai = scope.spawn(|| check_claude_ai(&agent));
        let openai = scope.spawn(|| check_openai(&agent));
        let google = scope.spawn(|| check_google(&agent, &country));
        (
            anthropic.join().unwrap_or_else(|_| Check::unreachable("Ошибка проверки Anthropic")),
            claude_ai.join().unwrap_or_else(|_| Check::unreachable("Ошибка проверки claude.ai")),
            openai.join().unwrap_or_else(|_| Check::unreachable("Ошибка проверки OpenAI")),
            google.join().unwrap_or_else(|_| Check::unreachable("Ошибка проверки Google")),
        )
    });

    Report {
        link: Link::Ok,
        link_note: String::new(),
        ip,
        country,
        anthropic,
        claude_ai,
        openai,
        google,
        latency_ms,
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn proxy() -> Proxy {
        Proxy {
            host: "127.0.0.1".into(),
            port: 1,
            user: None,
            pass: None,
            ..Proxy::default()
        }
    }

    #[test]
    fn handshake_to_closed_port_is_unreachable() {
        let result = handshake(&proxy());
        assert_eq!(result.link, Link::Unreachable);
        assert_eq!(result.note, "Не удалось подключиться к 127.0.0.1:1");
    }

    #[test]
    fn client_builds_with_an_ipv6_proxy() {
        let ipv6 = Proxy {
            host: "2001:db8::1".into(),
            port: 8080,
            user: None,
            pass: None,

            ..Proxy::default()
        };
        assert!(client(&ipv6).is_some(), "IPv6-прокси без логина");
        let with_login = Proxy {
            host: "2001:db8::1".into(),
            port: 8080,
            user: Some("u".into()),
            pass: Some("p".into()),

            ..Proxy::default()
        };
        assert!(client(&with_login).is_some(), "IPv6-прокси с логином");
        let socks = Proxy {
            host: "127.0.0.1".into(),
            port: 1080,
            protocol: ProxyProtocol::Socks5,
            user: Some("u".into()),
            pass: Some("p".into()),
            ..Proxy::default()
        };
        assert!(client(&socks).is_some(), "SOCKS5-прокси с логином");
    }

    /// Подставной прокси: читает запрос, отвечает `answer` и закрывает соединение.
    fn mock_proxy(answer: &'static str) -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut text = Vec::new();
                let mut chunk = [0u8; 4096];
                while let Ok(size) = stream.read(&mut chunk) {
                    if size == 0 {
                        break;
                    }
                    text.extend_from_slice(&chunk[..size]);
                    if text.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (port, rx)
    }

    fn handshake_with(port: u16, user: Option<&str>, pass: Option<&str>) -> Handshake {
        handshake(&Proxy {
            host: "127.0.0.1".into(),
            port,
            user: user.map(str::to_owned),
            pass: pass.map(str::to_owned),

            ..Proxy::default()
        })
    }

    #[test]
    fn handshake_sends_the_probe_and_reads_the_status_line() {
        let (port, seen) = mock_proxy("HTTP/1.1 200 Connection established\r\n\r\n");
        let result = handshake_with(port, Some("user"), Some("pass"));
        assert_eq!(result.link, Link::Ok);
        assert_eq!(result.note, "");
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            request,
            format!(
                "{PROBE}Proxy-Authorization: {}\r\n\r\n",
                super::proxy::auth_header(&Proxy {
                    host: String::new(),
                    port: 0,
                    user: Some("user".into()),
                    pass: Some("pass".into()),

                    ..Proxy::default()
                })
                .unwrap()
            )
        );

        // Без логина строки авторизации нет.
        let (port, seen) = mock_proxy("HTTP/1.1 200 OK\r\n\r\n");
        assert_eq!(handshake_with(port, None, None).link, Link::Ok);
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)).unwrap(), format!("{PROBE}\r\n"));
    }

    #[test]
    fn handshake_classifies_replies_like_the_original() {
        let (port, _) = mock_proxy("HTTP/1.1 407 Proxy Authentication Required\r\n\r\n");
        let result = handshake_with(port, None, None);
        assert_eq!(result.link, Link::Auth);
        assert_eq!(result.note, "Прокси не принял логин или пароль");

        let (port, _) = mock_proxy("HTTP/1.1 502 Bad Gateway\r\n\r\n");
        let result = handshake_with(port, None, None);
        assert_eq!(result.link, Link::Refused);
        assert_eq!(result.note, "Прокси отказал: HTTP/1.1 502 Bad Gateway");

        // Прокси принял запрос и закрыл соединение, ничего не ответив.
        let (port, _) = mock_proxy("");
        let result = handshake_with(port, None, None);
        assert_eq!(result.link, Link::Unreachable);
        assert_eq!(result.note, "Прокси не ответил");

        // Прокси оборвал соединение ещё до запроса: ошибка записи или пустой ответ —
        // в обоих случаях связи нет.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                drop(stream);
            }
        });
        let result = handshake_with(port, None, None);
        assert_eq!(result.link, Link::Unreachable);
        assert!(["Прокси не ответил", "Прокси закрыл соединение"].contains(&result.note.as_str()), "{}", result.note);
    }

    #[test]
    fn https_request_uses_native_tls_without_panicking() {
        let (port, seen) = mock_proxy("HTTP/1.1 200 Connection Established\r\n\r\n");
        let agent = client(&Proxy {
            host: "127.0.0.1".into(),
            port,
            user: None,
            pass: None,

            ..Proxy::default()
        })
        .unwrap();
        assert!(get(&agent, "https://example.invalid/", false, None).is_err());
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("CONNECT example.invalid:443 HTTP/1.1\r\n"), "{request}");
    }

    #[test]
    fn failed_report_is_empty() {
        let report = Report::failed(Link::Auth, "Прокси не принял логин или пароль");
        assert_eq!(report.link_note, "Прокси не принял логин или пароль");
        assert!(report.ip.is_empty() && report.country.is_empty());
        assert_eq!(report.anthropic.verdict, crate::model::Verdict::Skipped);
        assert!(report.to_json().starts_with("{\"link\":\"auth\",\"link_note\":\"Прокси не принял логин или пароль\""));
        assert!(!report.to_json().contains("null"));
    }
}
