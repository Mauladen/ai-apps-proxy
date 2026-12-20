//! Строка прокси: разбор, адрес для программ и заголовок авторизации,
//! а также поиск настроек прежней установки.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use crate::model::{Proxy, ProxyProtocol};

use super::config;

/// Непустая строка из одних цифр со значением 1…65535 (знак не допускается).
pub fn is_port(text: &str) -> bool {
    match text.parse::<u32>() {
        Ok(value) => (1..=65535).contains(&value) && !text.starts_with('+'),
        Err(_) => false,
    }
}

/// Непусто, без пробелов, без `@` и без `/`.
pub fn is_clean_host(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_whitespace() || c == '@' || c == '/')
}

/// Разбирает строку вроде `http://user:pass@host:8000`.
///
/// Правила разбора:
/// 1. обрезать пробелы; пустая строка — ошибка;
/// 2. схема `http`/`https` — HTTP-прокси, `socks5`/`socks5h` — SOCKS5, `socks4`/`socks4a` — ошибка, прочая — «непонятный тип»;
/// 3. от адреса отрезается всё с первого `/`;
/// 4. пробелы и `,` `|` `;` работают разделителями, пустые куски выбрасываются, куски склеиваются через `:`;
/// 5. есть `@`: та часть, что похожа на `хост:порт`, — адрес, другая — `логин:пароль`;
/// 6. без `@`: две части — `хост:порт`, четыре — `логин:пароль:хост:порт` или `хост:порт:логин:пароль`.
pub fn parse(raw: &str) -> Result<Proxy, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("пустая строка".into());
    }

    let (address, protocol) = match raw.split_once("://") {
        Some((scheme, rest)) => match scheme {
            "http" | "https" => (rest, ProxyProtocol::Http),
            "socks5" | "socks5h" => (rest, ProxyProtocol::Socks5),
            "socks4" | "socks4a" => {
                return Err("SOCKS4 не поддерживается, нужен SOCKS5 или HTTP(S)-прокси".into());
            }
            other => return Err(format!("непонятный тип прокси «{other}»")),
        },
        None => (raw, ProxyProtocol::Http),
    };

    let authority = address.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err("в строке нет адреса".into());
    }

    let normalize = |text: &str| {
        text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | ';'))
            .filter(|piece| !piece.is_empty())
            .collect::<Vec<_>>()
            .join(":")
    };

    let (host, port, login): (String, String, Option<(String, String)>) = if let Some((left, right)) = authority.rsplit_once('@') {
        // Адрес обычно справа от последнего `@`; `rsplit_once` не ломается на `@` в пароле.
        let right_address = normalize(right);
        if looks_like_host_port(&right_address) {
            let Some((user, pass)) = left.split_once(':') else {
                return Err("не разобрал логин с паролем: нужно «логин:пароль»".into());
            };
            let Some((host, port)) = split_host_port(&right_address) else {
                return Err("не разобрал, где адрес, а где логин с паролем".into());
            };
            (host.to_owned(), port.to_owned(), Some((user.to_owned(), pass.to_owned())))
        } else if let Some((left_address, right_login)) = authority.split_once('@') {
            let left_address = normalize(left_address);
            if !looks_like_host_port(&left_address) {
                return Err("не разобрал, где адрес, а где логин с паролем".into());
            }
            let Some((user, pass)) = right_login.split_once(':') else {
                return Err("не разобрал логин с паролем: нужно «логин:пароль»".into());
            };
            let Some((host, port)) = split_host_port(&left_address) else {
                return Err("не разобрал, где адрес, а где логин с паролем".into());
            };
            (host.to_owned(), port.to_owned(), Some((user.to_owned(), pass.to_owned())))
        } else {
            return Err("не разобрал, где адрес, а где логин с паролем".into());
        }
    } else {
        let normalized = normalize(authority);
        if normalized.starts_with('[') {
            let Some((host, port)) = split_host_port(&normalized) else {
                return Err(format!("«{normalized}» не похоже на адрес прокси"));
            };
            (host.to_owned(), port.to_owned(), None)
        } else {
            let parts: Vec<&str> = normalized.split(':').collect();
            match parts.as_slice() {
                [host, port] => (host.to_string(), port.to_string(), None),
                [a, b, c, d] => {
                    if is_port(d) && is_clean_host(c) {
                        (c.to_string(), d.to_string(), Some((a.to_string(), b.to_string())))
                    } else if is_port(b) && is_clean_host(a) {
                        (a.to_string(), b.to_string(), Some((c.to_string(), d.to_string())))
                    } else {
                        return Err("из четырёх частей не понял, какая из них порт".into());
                    }
                }
                [_, _, _] => return Err("три части — не хватает пароля или порта".into()),
                other => return Err(format!("ожидал от двух до четырёх частей, а получил {}", other.len())),
            }
        }
    };

    if !is_clean_host(&host) {
        return Err(format!("«{host}» не похоже на адрес прокси"));
    }
    if !is_port(&port) {
        return Err(format!("«{port}» не похоже на порт (нужно число 1–65535)"));
    }
    let port: u16 = port.parse().unwrap_or(0);

    // Логин и пароль: пустой логин при непустом пароле — ошибка; пустые оба — без авторизации.
    let (user, pass) = match login {
        Some((user, pass)) if user.is_empty() && !pass.is_empty() => {
            return Err("есть пароль, но нет логина".into());
        }
        Some((user, pass)) => (
            (!user.is_empty()).then_some(user),
            (!pass.is_empty()).then_some(pass),
        ),
        None => (None, None),
    };

    Ok(Proxy {
        host,
        port,
        protocol,
        has_password: false,
        user,
        pass,
    })
}

fn looks_like_host_port(text: &str) -> bool {
    split_host_port(text).is_some_and(|(host, port)| is_clean_host(host) && is_port(port))
}

/// Хост и порт из `хост:порт` или `[IPv6]:порт`.
fn split_host_port(text: &str) -> Option<(&str, &str)> {
    if let Some(rest) = text.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail.strip_prefix(':')?;
        return (!host.is_empty() && !port.is_empty()).then_some((host, port));
    }
    let (host, port) = text.rsplit_once(':')?;
    (!host.is_empty() && !port.is_empty()).then_some((host, port))
}

/// Кодирует логин и пароль для адреса: как есть остаются `A–Z a–z 0–9 - . _ ~`, прочее — `%XX`.
pub fn percent_encode(text: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(byte),
            _ => out.extend_from_slice(format!("%{byte:02X}").as_bytes()),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Адрес прокси для программ: `http://` или `socks5h://` + `[логин:пароль@]хост:порт`.
pub fn url(proxy: &Proxy) -> String {
    let scheme = match proxy.protocol {
        ProxyProtocol::Http => "http",
        ProxyProtocol::Socks5 => "socks5h",
    };
    let host = if proxy.host.contains(':') {
        format!("[{}]", proxy.host)
    } else {
        proxy.host.clone()
    };
    match &proxy.user {
        Some(user) if !user.is_empty() => format!(
            "{scheme}://{}:{}@{}:{}",
            percent_encode(user),
            percent_encode(proxy.pass.as_deref().unwrap_or("")),
            host,
            proxy.port
        ),
        _ => format!("{scheme}://{host}:{}", proxy.port),
    }
}

/// `Proxy-Authorization` для рукопожатия: без логина — `None`.
pub fn auth_header(proxy: &Proxy) -> Option<String> {
    let user = proxy.user.as_deref().unwrap_or("");
    if user.is_empty() {
        return None;
    }
    let pass = proxy.pass.as_deref().unwrap_or("");
    Some(format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    ))
}

// ---------- прежняя установка ----------

fn conf_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| unquote(value.trim()))
    })
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    if value.len() >= 2 && ((value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\''))) {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn proxy_from_parts(host: Option<&str>, port: Option<&str>, user: Option<&str>, pass: Option<&str>) -> Option<Proxy> {
    let host = host?;
    let port: u16 = port?.parse().ok()?;
    let make = |user: Option<&str>, pass: Option<&str>| Proxy {
        host: host.to_owned(),
        port,
        user: user.map(str::to_owned),
        pass: pass.map(str::to_owned),
        ..Proxy::default()
    };
    Some(match (user, pass) {
        (Some(user), pass) if !user.is_empty() => make(Some(user), pass.filter(|p| !p.is_empty())),
        _ => make(None, None),
    })
}

/// Настройки прежней установки: адрес прокси, если он там сохранился.
///
/// Источники по порядку: `config.json` приложения-предшественника, файлы
/// `~/.claude-proxy.conf`, `~/.codex-proxy.conf`, `~/.antigravity-proxy.conf`, `~/.dictator-proxy.conf`,
/// затем `config.json` в каталогах `ClaudeViaProxy`, `CodexViaProxy`, `AntigravityViaProxy`.
pub fn legacy_lookup() -> Option<Proxy> {
    let home = config::home_dir();
    let support = dirs::data_local_dir()?;
    legacy_lookup_in(&home, &support)
}

fn legacy_lookup_in(home: &Path, support: &Path) -> Option<Proxy> {
    // Предшественник: такое же хранилище, только в своём каталоге.
    let path = support.join("VelsProxy").join("config.json");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(found) = serde_json::from_str::<LegacyFile>(&text)
        && let Some(proxy) = found.proxy
    {
        return Some(proxy);
    }

    for name in ["claude", "codex", "antigravity", "dictator"] {
        let path: PathBuf = home.join(format!(".{name}-proxy.conf"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let host = conf_value(&text, "PROXY_HOST").filter(|value| !value.is_empty());
        if let Some(proxy) = proxy_from_parts(
            host,
            conf_value(&text, "PROXY_PORT"),
            conf_value(&text, "PROXY_USER"),
            conf_value(&text, "PROXY_PASS"),
        ) {
            return Some(proxy);
        }
    }

    for name in ["ClaudeViaProxy", "CodexViaProxy", "AntigravityViaProxy"] {
        let path = support.join(name).join("config.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let field = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        let port = value.get("ProxyPort").and_then(|v| v.as_u64()).map(|n| n.to_string());
        if let Some(proxy) = proxy_from_parts(
            field("ProxyHost").as_deref().filter(|value| !value.is_empty()),
            port.as_deref(),
            field("ProxyUser").as_deref(),
            field("ProxyPass").as_deref(),
        ) {
            return Some(proxy);
        }
    }

    None
}

#[derive(serde::Deserialize)]
struct LegacyFile {
    #[serde(default)]
    proxy: Option<Proxy>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy(host: &str, port: u16, user: Option<&str>, pass: Option<&str>) -> Proxy {
        Proxy {
            host: host.into(),
            port,
            user: user.map(str::to_owned),
            pass: pass.map(str::to_owned),
            ..Proxy::default()
        }
    }

    #[test]
    fn parses_common_forms() {
        assert_eq!(parse("1.2.3.4:8080").unwrap(), proxy("1.2.3.4", 8080, None, None));
        assert_eq!(parse("  http://1.2.3.4:8080  ").unwrap(), proxy("1.2.3.4", 8080, None, None));
        assert_eq!(parse("https://h:443/").unwrap(), proxy("h", 443, None, None));
        assert_eq!(parse("user:pass@1.2.3.4:8080").unwrap(), proxy("1.2.3.4", 8080, Some("user"), Some("pass")));
        assert_eq!(parse("https://u:p@h:443").unwrap(), proxy("h", 443, Some("u"), Some("p")));
        assert_eq!(
            parse("socks5://u:p@h:1080").unwrap(),
            Proxy { protocol: ProxyProtocol::Socks5, ..proxy("h", 1080, Some("u"), Some("p")) }
        );
        assert_eq!(
            parse("socks5h://h:1080").unwrap(),
            Proxy { protocol: ProxyProtocol::Socks5, ..proxy("h", 1080, None, None) }
        );
        assert_eq!(parse("1.2.3.4:8080:user:pass").unwrap(), proxy("1.2.3.4", 8080, Some("user"), Some("pass")));
        assert_eq!(parse("user:pass:1.2.3.4:8080").unwrap(), proxy("1.2.3.4", 8080, Some("user"), Some("pass")));
        assert_eq!(parse("1.2.3.4 8080").unwrap(), proxy("1.2.3.4", 8080, None, None));
        assert_eq!(parse("1.2.3.4:8080;u:p").unwrap(), proxy("1.2.3.4", 8080, Some("u"), Some("p")));
        assert_eq!(parse("u:p@ss@1.2.3.4:8080").unwrap(), proxy("1.2.3.4", 8080, Some("u"), Some("p@ss")));
        assert_eq!(parse("u:p,;|q@1.2.3.4:8080").unwrap(), proxy("1.2.3.4", 8080, Some("u"), Some("p,;|q")));
        assert_eq!(parse("u:p @ss@1.2.3.4 8080").unwrap(), proxy("1.2.3.4", 8080, Some("u"), Some("p @ss")));
        assert_eq!(parse("http://u:p@[2001:db8::1]:8080").unwrap(), proxy("2001:db8::1", 8080, Some("u"), Some("p")));
        assert_eq!(parse("[2001:db8::1]:8080").unwrap(), proxy("2001:db8::1", 8080, None, None));
    }

    #[test]
    fn reports_parse_errors() {
        assert_eq!(parse("   ").unwrap_err(), "пустая строка");
        assert_eq!(parse("socks4://h:1080").unwrap_err(), "SOCKS4 не поддерживается, нужен SOCKS5 или HTTP(S)-прокси");
        assert_eq!(parse("ftp://h:21").unwrap_err(), "непонятный тип прокси «ftp»");
        assert_eq!(parse("http:///").unwrap_err(), "в строке нет адреса");
        assert_eq!(parse("host:port").unwrap_err(), "«port» не похоже на порт (нужно число 1–65535)");
        assert_eq!(parse("a:b:c").unwrap_err(), "три части — не хватает пароля или порта");
        assert_eq!(parse("host").unwrap_err(), "ожидал от двух до четырёх частей, а получил 1");
        assert_eq!(parse("a:b:c:d:e").unwrap_err(), "ожидал от двух до четырёх частей, а получил 5");
        assert_eq!(parse("a:b:c:d").unwrap_err(), "из четырёх частей не понял, какая из них порт");
        assert_eq!(parse("x@y:z").unwrap_err(), "не разобрал, где адрес, а где логин с паролем");
        assert_eq!(parse(":pp@1.2.3.4:80").unwrap_err(), "есть пароль, но нет логина");
        assert_eq!(parse("1.2.3.4:0").unwrap_err(), "«0» не похоже на порт (нужно число 1–65535)");
        assert_eq!(parse("1.2.3.4:70000").unwrap_err(), "«70000» не похоже на порт (нужно число 1–65535)");
    }

    #[test]
    fn url_and_auth() {
        let plain = proxy("h", 8080, None, None);
        assert_eq!(url(&plain), "http://h:8080");
        assert_eq!(auth_header(&plain), None);
        let with_login = proxy("h", 8080, Some("u ser@x"), Some("п:1"));
        // По RFC 3986 кодируются все символы вне unreserved, включая не-ASCII байты.
        assert_eq!(url(&with_login), "http://u%20ser%40x:%D0%BF%3A1@h:8080");
        assert_eq!(auth_header(&with_login).as_deref(), Some("Basic dSBzZXJAeDrQvzox"));
        assert_eq!(percent_encode("a/b:c"), "a%2Fb%3Ac");
        let ipv6 = proxy("2001:db8::1", 8080, Some("u"), Some("p"));
        assert_eq!(url(&ipv6), "http://u:p@[2001:db8::1]:8080");
        assert_eq!(url(&proxy("2001:db8::1", 8080, None, None)), "http://[2001:db8::1]:8080");
        let socks = Proxy { protocol: ProxyProtocol::Socks5, ..proxy("h", 1080, Some("u"), Some("p")) };
        assert_eq!(url(&socks), "socks5h://u:p@h:1080");
    }

    #[test]
    fn parses_arbitrary_strings_without_panicking_and_keeps_invariants() {
        use proptest::prelude::*;
        proptest!(|(raw in ".{0,120}")| {
            if let Ok(parsed) = parse(&raw) {
                prop_assert!(!parsed.host.is_empty());
                prop_assert!(is_clean_host(&parsed.host));
                prop_assert!(parsed.port >= 1);
                prop_assert!(parsed.user.is_some() || parsed.pass.is_none());
            }
        });
    }

    #[test]
    fn url_roundtrips_through_parse_for_safe_components() {
        use proptest::prelude::*;
        let host = "[a-z0-9][a-z0-9.-]{0,18}[a-z0-9]|[a-z0-9]";
        let token = "[a-zA-Z0-9._-]{1,12}";
        proptest!(|(
            host in host,
            port in 1u16..=65535,
            user in prop::option::of(token),
            pass in prop::option::of(token),
            socks in any::<bool>(),
        )| {
            let pass = if user.is_some() { pass } else { None };
            let proxy = Proxy {
                host,
                port,
                protocol: if socks { ProxyProtocol::Socks5 } else { ProxyProtocol::Http },
                has_password: false,
                user,
                pass,
            };
            let text = url(&proxy);
            prop_assert_eq!(parse(&text).unwrap(), proxy);
        });
    }

    #[test]
    fn legacy_lookup_reads_sources_in_order_from_the_given_directories() {
        let root = std::env::temp_dir().join(format!("ai-apps-proxy-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let support = root.join("support");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&support).unwrap();

        assert_eq!(legacy_lookup_in(&home, &support), None, "пустые каталоги");

        // Старый oauth-конфиг предшественника: файл .conf важнее ViaProxy.
        std::fs::create_dir_all(support.join("ClaudeViaProxy")).unwrap();
        std::fs::write(
            support.join("ClaudeViaProxy/config.json"),
            r#"{"ProxyHost":"via.example","ProxyPort":3128,"ProxyUser":"u","ProxyPass":"p"}"#,
        )
        .unwrap();
        let from_dir = legacy_lookup_in(&home, &support).unwrap();
        assert_eq!(from_dir.host, "via.example");
        assert_eq!(from_dir.port, 3128);
        assert_eq!(from_dir.user.as_deref(), Some("u"));
        assert_eq!(from_dir.pass.as_deref(), Some("p"));

        std::fs::write(
            home.join(".codex-proxy.conf"),
            "PROXY_HOST='conf.example'\nPROXY_PORT=\"8080\"\nPROXY_USER='u'\nPROXY_PASS='p'\n",
        )
        .unwrap();
        let from_conf = legacy_lookup_in(&home, &support).unwrap();
        assert_eq!(from_conf.host, "conf.example");
        assert_eq!(from_conf.port, 8080);
        assert_eq!(from_conf.user.as_deref(), Some("u"));
        assert_eq!(from_conf.pass.as_deref(), Some("p"));

        std::fs::create_dir_all(support.join("VelsProxy")).unwrap();
        std::fs::write(
            support.join("VelsProxy/config.json"),
            r#"{"proxy":{"host":"vels.example","port":443}}"#,
        )
        .unwrap();
        let from_vels = legacy_lookup_in(&home, &support).unwrap();
        assert_eq!(from_vels.host, "vels.example");
        assert_eq!(from_vels.port, 443);
        assert_eq!(from_vels.user, None);

        let _ = std::fs::remove_dir_all(&root);
    }
}
