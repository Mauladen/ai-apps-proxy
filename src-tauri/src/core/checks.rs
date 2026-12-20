//! Проверка прокси (`check_proxy`): рукопожатие с прокси, IP и страна, четыре сервиса.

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
/// Имя программы в заголовке User-Agent.
const USER_AGENT: &str = "Mozilla/5.0 (AIAppsProxy)";

const PROBE: &str = "CONNECT api.ipify.org:443 HTTP/1.1\r\nHost: api.ipify.org:443\r\n";
const IP_URL: &str = "https://api.ipify.org";
const COUNTRY_URL: &str = "https://ipinfo.io/country";
const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const CLAUDE_AI_URL: &str = "https://claude.ai/";
const OPENAI_URL: &str = "https://api.openai.com/v1/models";
const GOOGLE_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";

/// Страны, где Google не обслуживает Antigravity.
const GOOGLE_BLOCKED: [&str; 9] = ["RU", "BY", "CN", "HK", "MO", "IR", "KP", "SY", "CU"];

/// Размер буфера для чтения первой строки ответа рукопожатия.
const PROBE_BUFFER: usize = 512;
/// Сколько тела ответа достаточно для поиска региональной блокировки OpenAI.
const OPENAI_BODY_LIMIT: usize = 16 * 1024;

/// Адреса проверок; в тестах подменяются локальными.
struct Endpoints<'a> {
    ip: &'a str,
    country: &'a str,
    anthropic: &'a str,
    claude_ai: &'a str,
    openai: &'a str,
    google: &'a str,
}

const REAL_ENDPOINTS: Endpoints<'static> = Endpoints {
    ip: IP_URL,
    country: COUNTRY_URL,
    anthropic: ANTHROPIC_URL,
    claude_ai: CLAUDE_AI_URL,
    openai: OPENAI_URL,
    google: GOOGLE_URL,
};

struct Handshake {
    link: Link,
    note: String,
}

/// Читает первую строку ответа прокси кусками до `PROBE_BUFFER` байт.
fn read_status_line(stream: &mut impl Read, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let mut buffer = [0u8; PROBE_BUFFER];
    let mut len = 0;
    loop {
        if Instant::now() >= deadline {
            return Err("Прокси не ответил".into());
        }
        if len == buffer.len() {
            break;
        }
        match stream.read(&mut buffer[len..]) {
            Ok(0) => {
                if len == 0 {
                    return Err("Прокси не ответил".into());
                }
                break;
            }
            Ok(size) => {
                len += size;
                if let Some(at) = buffer[..len].iter().position(|&byte| byte == b'\n') {
                    let line = String::from_utf8_lossy(&buffer[..at]);
                    return Ok(line.trim_end_matches('\r').trim().to_owned());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err("Прокси не ответил".into());
            }
            Err(_) => {
                if len == 0 {
                    return Err("Прокси закрыл соединение".into());
                }
                break;
            }
        }
    }
    let text = String::from_utf8_lossy(&buffer[..len]);
    Ok(text.split(['\r', '\n']).next().unwrap_or("").trim().to_owned())
}

fn classify_handshake(first: &str) -> Handshake {
    let first = first.trim();
    match first.split_whitespace().nth(1) {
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
    let address = if saved.host.contains(':') {
        format!("[{}]:{}", saved.host, saved.port)
    } else {
        format!("{}:{}", saved.host, saved.port)
    };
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

    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    match read_status_line(&mut stream, READ_TIMEOUT) {
        Ok(first) => classify_handshake(&first),
        Err(note) => fail(note),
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
fn classify_ip(status: u16, body: &str) -> String {
    if !two_xx(status) {
        return String::new();
    }
    let text = body.trim();
    if text.contains(' ') || text.contains('<') {
        String::new()
    } else {
        text.to_owned()
    }
}

/// Код страны: 2xx, ровно две заглавные латинские буквы.
fn classify_country(status: u16, body: &str) -> String {
    let text = body.trim();
    if two_xx(status) && text.len() == 2 && text.chars().all(|c| c.is_ascii_uppercase()) {
        text.to_owned()
    } else {
        String::new()
    }
}

/// Заголовок `location` годится, только если все его байты — таб или видимый ASCII.
fn visible_location(location: Option<String>) -> Option<String> {
    location.filter(|value| value.bytes().all(|b| b == b'\t' || (0x20..=0x7e).contains(&b)))
}

fn classify_claude_ai(status: u16, location: Option<String>) -> Check {
    let location = visible_location(location);
    if let Some(value) = &location
        && value.contains("unavailable-in-region")
    {
        return Check::region(status, "claude.ai не обслуживает страну этого IP");
    }
    let mut check = Check::ok(status);
    check.note = location;
    check
}

fn classify_openai(status: u16, body: &str) -> Check {
    let body = body.trim();
    let blocked = body.contains("unsupported_country") || body.contains("Country, region, or territory not supported");
    if blocked || status == 403 {
        Check::region(status, "OpenAI не обслуживает страну этого IP")
    } else {
        Check::ok(status)
    }
}

fn classify_google(status: u16, country: &str) -> Check {
    if GOOGLE_BLOCKED.contains(&country) {
        Check::region(status, format!("Google не обслуживает Antigravity в стране {country}"))
    } else {
        Check::ok(status)
    }
}

fn fetch_ip(agent: &ureq::Agent, url: &str) -> String {
    let Ok(reply) = get(agent, url, true, Some(256)) else {
        return String::new();
    };
    classify_ip(reply.status, &reply.body)
}

fn fetch_country(agent: &ureq::Agent, url: &str) -> String {
    let Ok(reply) = get(agent, url, true, Some(64)) else {
        return String::new();
    };
    classify_country(reply.status, &reply.body)
}

fn check_anthropic(agent: &ureq::Agent, url: &str) -> Check {
    match get(agent, url, true, None) {
        // Любой ответ сервиса означает, что он доступен.
        Ok(reply) => Check::ok(reply.status),
        Err(()) => Check::unreachable("Через прокси до api.anthropic.com не достучаться"),
    }
}

fn check_claude_ai(agent: &ureq::Agent, url: &str) -> Check {
    let Ok(reply) = get(agent, url, false, None) else {
        return Check::unreachable("Через прокси до claude.ai не достучаться");
    };
    classify_claude_ai(reply.status, reply.location)
}

fn check_openai(agent: &ureq::Agent, url: &str) -> Check {
    let Ok(reply) = get(agent, url, true, Some(OPENAI_BODY_LIMIT)) else {
        return Check::unreachable("Через прокси до api.openai.com не достучаться");
    };
    classify_openai(reply.status, &reply.body)
}

fn check_google(agent: &ureq::Agent, url: &str, country: &str) -> Check {
    let Ok(reply) = post_json(agent, url) else {
        return Check::unreachable("Через прокси до Google не достучаться");
    };
    classify_google(reply.status, country)
}

/// Проверка сохранённого прокси.
pub fn run(saved: &Proxy) -> Report {
    run_with(saved, &REAL_ENDPOINTS)
}

fn run_with(saved: &Proxy, endpoints: &Endpoints<'_>) -> Report {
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
        let ip = scope.spawn(|| fetch_ip(&agent, endpoints.ip));
        let country = scope.spawn(|| fetch_country(&agent, endpoints.country));
        (ip.join().unwrap_or_default(), country.join().unwrap_or_default())
    });

    // Четыре проверки — параллельно, после страны.
    let (anthropic, claude_ai, openai, google) = std::thread::scope(|scope| {
        let anthropic = scope.spawn(|| check_anthropic(&agent, endpoints.anthropic));
        let claude_ai = scope.spawn(|| check_claude_ai(&agent, endpoints.claude_ai));
        let openai = scope.spawn(|| check_openai(&agent, endpoints.openai));
        let google = scope.spawn(|| check_google(&agent, endpoints.google, &country));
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
    use std::sync::{Arc, Mutex};

    fn proxy() -> Proxy {
        Proxy {
            host: "127.0.0.1".into(),
            port: 1,
            ..Proxy::default()
        }
    }

    #[test]
    fn status_line_is_read_in_fragments() {
        struct Fragments(Vec<Vec<u8>>);
        impl Read for Fragments {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let chunk = self.0.remove(0);
                let size = chunk.len().min(buf.len());
                buf[..size].copy_from_slice(&chunk[..size]);
                Ok(size)
            }
        }
        let mut stream = Fragments(vec![b"HTTP/1.1 ".to_vec(), b"200 OK\r\n".to_vec()]);
        assert_eq!(read_status_line(&mut stream, READ_TIMEOUT).unwrap(), "HTTP/1.1 200 OK");
        let mut empty = Fragments(Vec::new());
        assert_eq!(read_status_line(&mut empty, READ_TIMEOUT).unwrap_err(), "Прокси не ответил");
        let mut no_newline = Fragments(vec![b"HTTP/1.1 502 Bad Gateway".to_vec()]);
        assert_eq!(read_status_line(&mut no_newline, READ_TIMEOUT).unwrap(), "HTTP/1.1 502 Bad Gateway");
        let mut expired = Fragments(vec![b"HTTP/1.1 ".to_vec()]);
        assert_eq!(read_status_line(&mut expired, Duration::ZERO).unwrap_err(), "Прокси не ответил");
    }

    #[test]
    fn status_line_retries_after_interrupted_read() {
        struct InterruptedOnce {
            data: &'static [u8],
            interrupted: bool,
        }
        impl Read for InterruptedOnce {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.interrupted {
                    self.interrupted = true;
                    return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                }
                let size = self.data.len().min(buf.len());
                buf[..size].copy_from_slice(&self.data[..size]);
                self.data = &self.data[size..];
                Ok(size)
            }
        }
        let mut stream = InterruptedOnce { data: b"HTTP/1.1 200 OK\r\n", interrupted: false };
        assert_eq!(read_status_line(&mut stream, READ_TIMEOUT).unwrap(), "HTTP/1.1 200 OK");
    }

    #[test]
    fn status_line_times_out_after_partial_bytes() {
        struct Stalled {
            data: &'static [u8],
        }
        impl Read for Stalled {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.data.is_empty() {
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "таймаут"));
                }
                let size = self.data.len().min(buf.len());
                buf[..size].copy_from_slice(&self.data[..size]);
                self.data = &self.data[size..];
                Ok(size)
            }
        }
        let mut stream = Stalled { data: b"HTTP/1.1 " };
        assert_eq!(read_status_line(&mut stream, READ_TIMEOUT).unwrap_err(), "Прокси не ответил");
    }

    #[test]
    fn handshake_status_lines_are_classified() {
        let ok = classify_handshake("HTTP/1.1 200 Connection established");
        assert_eq!(ok.link, Link::Ok);
        assert_eq!(ok.note, "");
        let auth = classify_handshake("HTTP/1.1 407 Proxy Authentication Required");
        assert_eq!(auth.link, Link::Auth);
        assert_eq!(auth.note, "Прокси не принял логин или пароль");
        let refused = classify_handshake("HTTP/1.1 502 Bad Gateway");
        assert_eq!(refused.link, Link::Refused);
        assert_eq!(refused.note, "Прокси отказал: HTTP/1.1 502 Bad Gateway");
        let garbage = classify_handshake("");
        assert_eq!(garbage.link, Link::Refused);
        assert_eq!(garbage.note, "Прокси отказал: ");
    }

    #[test]
    fn response_classifiers_handle_status_and_region_rules() {
        assert_eq!(classify_ip(200, " 203.0.113.7\n"), "203.0.113.7");
        assert_eq!(classify_ip(500, "203.0.113.7"), "");
        assert_eq!(classify_ip(200, "203.0.113.7 extra"), "");
        assert_eq!(classify_ip(200, "<html>"), "");

        assert_eq!(classify_country(200, " US\n"), "US");
        assert_eq!(classify_country(200, "us"), "");
        assert_eq!(classify_country(200, "USA"), "");
        assert_eq!(classify_country(403, "US"), "");

        let ok = classify_claude_ai(200, None);
        assert_eq!(ok.verdict, crate::model::Verdict::Ok);
        assert_eq!(ok.note, None);
        let located = classify_claude_ai(302, Some("https://claude.ai/login".into()));
        assert_eq!(located.verdict, crate::model::Verdict::Ok);
        assert_eq!(located.code.as_deref(), Some("302"));
        assert_eq!(located.note.as_deref(), Some("https://claude.ai/login"));
        let region = classify_claude_ai(302, Some("https://claude.ai/unavailable-in-region".into()));
        assert_eq!(region.verdict, crate::model::Verdict::Region);
        assert_eq!(region.note.as_deref(), Some("claude.ai не обслуживает страну этого IP"));
        let bad_header = classify_claude_ai(302, Some("bad\nlocation".into()));
        assert_eq!(bad_header.verdict, crate::model::Verdict::Ok);
        assert_eq!(bad_header.note, None);

        assert_eq!(classify_openai(403, "").verdict, crate::model::Verdict::Region);
        assert_eq!(
            classify_openai(200, "{\"error\":{\"code\":\"unsupported_country\"}}").verdict,
            crate::model::Verdict::Region
        );
        assert_eq!(
            classify_openai(200, "Country, region, or territory not supported").verdict,
            crate::model::Verdict::Region
        );
        let openai_ok = classify_openai(200, "{\"data\":[]}");
        assert_eq!(openai_ok.verdict, crate::model::Verdict::Ok);
        assert_eq!(openai_ok.code.as_deref(), Some("200"));

        for country in GOOGLE_BLOCKED {
            let check = classify_google(200, country);
            assert_eq!(check.verdict, crate::model::Verdict::Region, "{country}");
            assert_eq!(check.note.as_deref(), Some(format!("Google не обслуживает Antigravity в стране {country}").as_str()));
        }
        assert_eq!(classify_google(200, "US").verdict, crate::model::Verdict::Ok);
        assert_eq!(classify_google(400, "DE").verdict, crate::model::Verdict::Ok);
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
    fn handshake_reads_a_fragmented_reply() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut head = [0u8; 256];
                let _ = stream.read(&mut head);
                let _ = stream.write_all(b"HTTP/1.1 ");
                std::thread::sleep(Duration::from_millis(30));
                let _ = stream.write_all(b"200 Connection established\r\n\r\n");
            }
        });
        let result = handshake_with(port, None, None);
        assert_eq!(result.link, Link::Ok, "{}", result.note);
        assert_eq!(result.note, "");
    }

    #[test]
    fn handshake_classifies_proxy_replies() {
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
            ..Proxy::default()
        })
        .unwrap();
        assert!(get(&agent, "https://example.invalid/", false, None).is_err());
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("CONNECT example.invalid:443 HTTP/1.1\r\n"), "{request}");
    }

    /// Подставной HTTP-прокси для проверки `run_with`: отвечает по хосту запроса.
    fn mock_endpoint_proxy(country: &'static str) -> u16 {
        fn read_head(stream: &mut std::net::TcpStream) -> Option<String> {
            let mut head = Vec::new();
            let mut chunk = [0u8; 4096];
            while let Ok(size) = stream.read(&mut chunk) {
                if size == 0 {
                    break;
                }
                head.extend_from_slice(&chunk[..size]);
                if head.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            (!head.is_empty()).then(|| String::from_utf8_lossy(&head).into_owned())
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let country = Arc::new(Mutex::new(country.to_owned()));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let country = Arc::clone(&country);
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let Some(connect_head) = read_head(&mut stream) else {
                        return;
                    };
                    let first = connect_head.lines().next().unwrap_or("");
                    let mut words = first.split_whitespace();
                    let method = words.next().unwrap_or("");
                    let target = words.next().unwrap_or("");
                    let mut host = if method == "CONNECT" {
                        if stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err() {
                            return;
                        }
                        target.split(':').next().unwrap_or("").to_owned()
                    } else {
                        target.to_owned()
                    };
                    let Some(request) = read_head(&mut stream) else {
                        return;
                    };
                    let request_first = request.lines().next().unwrap_or("");
                    if request_first != first {
                        // После CONNECT клиент шлёт обычный запрос внутри туннеля.
                        let mut words = request_first.split_whitespace();
                        words.next();
                        let path = words.next().unwrap_or("");
                        host = format!("{host} {path}");
                    }
                    let (status, headers, body) = if host.contains("ip.test") {
                        (200, String::new(), "203.0.113.9".to_owned())
                    } else if host.contains("country.test") {
                        (200, String::new(), country.lock().unwrap().clone())
                    } else if host.contains("anthropic.test") {
                        (400, String::new(), String::new())
                    } else if host.contains("claude.test") {
                        (302, "Location: https://claude.test/login\r\n".to_owned(), String::new())
                    } else if host.contains("openai.test") {
                        (200, String::new(), "{\"data\":[]}".to_owned())
                    } else if host.contains("google.test") {
                        (200, String::new(), String::new())
                    } else {
                        (500, String::new(), String::new())
                    };
                    let response = format!(
                        "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        port
    }

    #[test]
    fn run_collects_ip_country_and_all_four_checks_through_the_proxy() {
        let port = mock_endpoint_proxy("US");
        let saved = Proxy {
            host: "127.0.0.1".into(),
            port,
            ..Proxy::default()
        };
        let endpoints = Endpoints {
            ip: "http://ip.test/",
            country: "http://country.test/",
            anthropic: "http://anthropic.test/",
            claude_ai: "http://claude.test/",
            openai: "http://openai.test/",
            google: "http://google.test/",
        };
        let report = run_with(&saved, &endpoints);
        assert_eq!(report.link, Link::Ok, "{}", report.link_note);
        assert_eq!(report.link_note, "");
        assert_eq!(report.ip, "203.0.113.9");
        assert_eq!(report.country, "US");
        assert_eq!(report.anthropic.verdict, crate::model::Verdict::Ok);
        assert_eq!(report.anthropic.code.as_deref(), Some("400"));
        assert_eq!(report.claude_ai.verdict, crate::model::Verdict::Ok);
        assert_eq!(report.claude_ai.note.as_deref(), Some("https://claude.test/login"));
        assert_eq!(report.openai.verdict, crate::model::Verdict::Ok);
        assert_eq!(report.google.verdict, crate::model::Verdict::Ok);
        assert!(report.latency_ms.is_some());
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
