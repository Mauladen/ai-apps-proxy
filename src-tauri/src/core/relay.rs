//! Локальный релей: HTTP-прокси на `127.0.0.1`, который адреса включённых программ
//! отправляет через сохранённый прокси, а всё остальное пускает напрямую.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use crate::model::{Proxy, ProxyProtocol};

use super::{apps, config, proxy, service};

use config::Config;

/// Ожидание заголовка запроса от клиента.
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Ожидание ответа вышестоящего прокси.
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(20);
/// Соединение с целью напрямую.
const DIRECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Максимальное время простоя установленного соединения.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Предел одновременных клиентских соединений.
const MAX_CONNECTIONS: usize = 256;
/// Предел одновременных DNS-запросов в отдельных потоках.
const MAX_DNS_LOOKUPS: usize = 64;
/// Предел размера заголовка.
const HEAD_LIMIT: usize = 65536;
/// Порт разового релея по умолчанию и сколько портов перебирать.
const CLI_PORT: u16 = 8899;
const CLI_TRIES: u16 = 12;
/// Имя программы в ответе клиенту.
const AGENT: &str = "Proxy-Agent: ai-apps-proxy";

const BAD_REQUEST: &str = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const BAD_GATEWAY: &str = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const TOO_MANY: &str = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const OK_DIRECT: &str = "HTTP/1.1 200 Connection Established\r\n\r\n";
static ACTIVE_CONNECTIONS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_DNS_LOOKUPS: AtomicUsize = AtomicUsize::new(0);

/// Куда идёт запрос.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// `GET /proxy.pac`.
    Pac,
    /// `CONNECT host:port`.
    Connect { host: String, port: u16 },
    /// Обычный запрос через прокси: `GET http://host:port/path`.
    Plain {
        method: String,
        host: String,
        port: u16,
        /// Путь с запросом: `/path?query`.
        path: String,
    },
}

/// Настройки, с которыми обслуживается соединение.
struct Settings<'a> {
    routing: &'a CompiledRouting,
    pac_path: &'a Path,
}

/// Скомпилированные правила маршрутизации: включённые программы
/// и предвычисленные суффиксы `.{домен}`.
struct CompiledRouting {
    config: Config,
    domains: Vec<&'static str>,
    suffixes: Vec<String>,
}

impl CompiledRouting {
    fn new(config: Config) -> Self {
        let mut domains: Vec<&'static str> = config
            .routed
            .iter()
            .flat_map(|id| apps::domains(id))
            .collect();
        domains.sort_unstable();
        domains.dedup();
        let suffixes = domains.iter().map(|domain| format!(".{domain}")).collect();
        Self {
            config,
            domains,
            suffixes,
        }
    }

    fn upstream_for(&self, host: &str) -> Option<Proxy> {
        let saved = self.config.proxy.clone()?;
        let host = host.to_ascii_lowercase();
        let known = self.domains.iter().any(|domain| host == *domain)
            || self.suffixes.iter().any(|suffix| host.ends_with(suffix));
        known.then_some(saved)
    }
}

/// Приёмник строк журнала.
type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Настройки для нового соединения.
type Loader = Arc<dyn Fn() -> (Arc<CompiledRouting>, PathBuf) + Send + Sync>;

/// Читает заголовок до `\r\n\r\n`; возвращает заголовок целиком и байты после него.
fn read_head(stream: &mut TcpStream, limit: usize) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut buffer: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(at) = find_end(&buffer) {
            if at + 4 > limit {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "заголовок слишком велик"));
            }
            let rest = buffer.split_off(at + 4);
            return Ok((buffer, rest));
        }
        if buffer.len() > limit {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "заголовок слишком велик"));
        }
        let size = stream.read(&mut chunk)?;
        if size == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "соединение закрыто"));
        }
        buffer.extend_from_slice(&chunk[..size]);
    }
}

fn find_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

/// Первая строка заголовка и остаток заголовка после неё (без последней пустой строки).
fn split_head(head: &[u8]) -> (String, Vec<u8>) {
    let text = String::from_utf8_lossy(head);
    let (first, rest) = match text.split_once("\r\n") {
        Some((first, rest)) => (first.to_owned(), rest),
        None => (text.into_owned(), ""),
    };
    let rest = rest.strip_suffix("\r\n").unwrap_or(rest);
    (first, rest.as_bytes().to_vec())
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.split("\r\n").next().unwrap_or("").to_owned()
}

/// Разбор запроса: ровно три слова; `GET /proxy.pac`, `CONNECT` или адрес с `http://`.
fn parse_target(head: &[u8]) -> Option<(Target, String)> {
    let (line, _) = split_head(head);
    let mut words = line.split_whitespace();
    let method = words.next()?;
    let target = words.next()?;
    let version = words.next()?;
    if words.next().is_some() {
        return None;
    }

    if method.eq_ignore_ascii_case("GET") && target.starts_with("/proxy.pac") {
        return Some((Target::Pac, version.to_owned()));
    }
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = parse_authority(target, None)?;
        return Some((Target::Connect { host, port }, version.to_owned()));
    }
    if let Some(rest) = target.strip_prefix("http://") {
        // `http://host:port/path?запрос`: адрес — до первого `/`, путь — всё после него.
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = parse_authority(authority, Some(80))?;
        let path = if path.is_empty() { "/".to_owned() } else { format!("/{path}") };
        return Some((
            Target::Plain {
                method: method.to_owned(),
                host,
                port,
                path,
            },
            version.to_owned(),
        ));
    }
    None
}

/// `host:port` или `[IPv6]:port`; для обычного HTTP-запроса порт по умолчанию 80.
fn parse_authority(text: &str, default_port: Option<u16>) -> Option<(String, u16)> {
    if let Some(rest) = text.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        let port = match tail {
            "" => default_port?,
            _ => tail.strip_prefix(':')?.parse().ok()?,
        };
        return Some((host.to_owned(), port));
    }
    match text.rsplit_once(':') {
        Some((host, port)) => {
            if host.is_empty() || port.is_empty() {
                return None;
            }
            Some((host.to_owned(), port.parse().ok()?))
        }
        None => {
            if text.is_empty() {
                return None;
            }
            Some((text.to_owned(), default_port?))
        }
    }
}

#[cfg(test)]
fn upstream_for(host: &str, config: &Config) -> Option<Proxy> {
    CompiledRouting::new(config.clone()).upstream_for(host)
}

pub fn connect_with_timeout(host: &str, port: u16, timeout: Duration) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + timeout;
    let addresses = if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else {
        // getaddrinfo не умеет таймаут: разрешение идёт в отдельном потоке, а ждём не дольше timeout.
        if !try_reserve_connection(&ACTIVE_DNS_LOOKUPS, MAX_DNS_LOOKUPS) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "слишком много DNS-запросов",
            ));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let lookup = host.to_owned();
        let spawned = std::thread::Builder::new()
            .name("dns-lookup".into())
            .spawn(move || {
                struct LookupGuard;
                impl Drop for LookupGuard {
                    fn drop(&mut self) {
                        ACTIVE_DNS_LOOKUPS.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _guard = LookupGuard;
                let result = (lookup.as_str(), port)
                    .to_socket_addrs()
                    .map(|addresses| addresses.collect::<Vec<_>>());
                let _ = tx.send(result);
            });
        if let Err(err) = spawned {
            ACTIVE_DNS_LOOKUPS.fetch_sub(1, Ordering::SeqCst);
            return Err(std::io::Error::other(format!(
                "не удалось запустить поток DNS: {err}"
            )));
        }
        match rx.recv_timeout(timeout) {
            Ok(result) => result?,
            Err(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "DNS не ответил вовремя",
                ));
            }
        }
    };
    let mut last = std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "нет адресов");
    for address in addresses {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match TcpStream::connect_timeout(&address, left) {
            Ok(stream) => return Ok(stream),
            Err(err) => last = err,
        }
    }
    Err(last)
}

/// Почему не удалось установить соединение через SOCKS5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocksErrorKind {
    Auth,
    Refused,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocksError {
    pub kind: SocksErrorKind,
    pub note: String,
}

impl SocksError {
    fn auth(note: impl Into<String>) -> Self {
        Self { kind: SocksErrorKind::Auth, note: note.into() }
    }

    fn refused(note: impl Into<String>) -> Self {
        Self { kind: SocksErrorKind::Refused, note: note.into() }
    }

    fn unreachable(note: impl Into<String>) -> Self {
        Self { kind: SocksErrorKind::Unreachable, note: note.into() }
    }
}

fn socks_read(stream: &mut TcpStream, buf: &mut [u8]) -> Result<(), SocksError> {
    stream.read_exact(buf).map_err(|err| match err.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => SocksError::unreachable("Прокси не ответил"),
        _ => SocksError::unreachable("Прокси закрыл соединение"),
    })
}

/// SOCKS5 (RFC 1928) с авторизацией логином и паролем (RFC 1929).
/// Имя цели передаётся прокси как домен — DNS решает сервер прокси.
pub fn socks5_connect(saved: &Proxy, host: &str, port: u16, timeout: Duration) -> Result<TcpStream, SocksError> {
    let mut stream = connect_with_timeout(&saved.host, saved.port, timeout).map_err(|err| {
        SocksError::unreachable(format!("Нет связи с прокси {}:{} — {err}", saved.host, saved.port))
    })?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let user = saved.user.as_deref().unwrap_or("");
    let pass = saved.pass.as_deref().unwrap_or("");

    let mut greeting = vec![0x05];
    if user.is_empty() {
        greeting.extend_from_slice(&[0x01, 0x00]);
    } else {
        greeting.extend_from_slice(&[0x02, 0x00, 0x02]);
    }
    stream.write_all(&greeting).map_err(|_| SocksError::unreachable("Прокси закрыл соединение"))?;
    let mut choice = [0u8; 2];
    socks_read(&mut stream, &mut choice)?;
    if choice[0] != 0x05 {
        return Err(SocksError::unreachable("Неожиданный ответ SOCKS-прокси"));
    }
    match choice[1] {
        0x00 => {}
        0x02 => {
            if user.is_empty() {
                return Err(SocksError::auth("SOCKS-прокси требует логин и пароль"));
            }
            if user.len() > 255 || pass.len() > 255 {
                return Err(SocksError::auth("Слишком длинный логин или пароль для SOCKS5"));
            }
            let mut auth = vec![0x01, user.len() as u8];
            auth.extend_from_slice(user.as_bytes());
            auth.push(pass.len() as u8);
            auth.extend_from_slice(pass.as_bytes());
            stream.write_all(&auth).map_err(|_| SocksError::unreachable("Прокси закрыл соединение"))?;
            let mut answer = [0u8; 2];
            socks_read(&mut stream, &mut answer)?;
            if answer[1] != 0x00 {
                return Err(SocksError::auth("Прокси не принял логин или пароль"));
            }
        }
        0xFF => return Err(SocksError::auth("SOCKS-прокси не принял способ авторизации")),
        other => {
            return Err(SocksError::unreachable(format!(
                "SOCKS-прокси выбрал непонятный способ авторизации: {other}"
            )));
        }
    }

    let mut request = vec![0x05, 0x01, 0x00];
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        request.push(0x01);
        request.extend_from_slice(&ip.octets());
    } else if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        request.push(0x04);
        request.extend_from_slice(&ip.octets());
    } else {
        let bytes = host.as_bytes();
        if bytes.is_empty() || bytes.len() > 255 {
            return Err(SocksError::unreachable(format!("«{host}» не похоже на адрес для SOCKS5")));
        }
        request.push(0x03);
        request.push(bytes.len() as u8);
        request.extend_from_slice(bytes);
    }
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).map_err(|_| SocksError::unreachable("Прокси закрыл соединение"))?;

    let mut head = [0u8; 4];
    socks_read(&mut stream, &mut head)?;
    if head[0] != 0x05 {
        return Err(SocksError::unreachable("Неожиданный ответ SOCKS-прокси"));
    }
    if head[1] != 0x00 {
        let reason = match head[1] {
            0x01 => "общий сбой",
            0x02 => "соединение запрещено",
            0x03 => "сеть недоступна",
            0x04 => "хост недоступен",
            0x05 => "в соединении отказано",
            0x06 => "истёк TTL",
            0x07 => "команда не поддерживается",
            0x08 => "тип адреса не поддерживается",
            _ => "неизвестная ошибка",
        };
        return Err(SocksError::refused(format!("SOCKS-прокси отказал: {reason}")));
    }
    let skip = match head[3] {
        0x01 => 4,
        0x04 => 16,
        0x03 => {
            let mut len = [0u8; 1];
            socks_read(&mut stream, &mut len)?;
            len[0] as usize
        }
        _ => return Err(SocksError::unreachable("Неожиданный тип адреса в ответе SOCKS-прокси")),
    };
    let mut bound = vec![0u8; skip + 2];
    socks_read(&mut stream, &mut bound)?;
    Ok(stream)
}

/// Пересылает байты в обе стороны, пока одна из них не закроется или обе не затихнут.
fn pipe(client: &mut TcpStream, remote: &mut TcpStream) {
    pipe_with_idle(client, remote, IDLE_TIMEOUT);
}

fn pipe_with_idle(client: &mut TcpStream, remote: &mut TcpStream, idle: Duration) {
    let (Ok(mut client_read), Ok(mut remote_write)) = (client.try_clone(), remote.try_clone()) else {
        return;
    };
    let (Ok(mut remote_read), Ok(mut client_write)) = (remote.try_clone(), client.try_clone()) else {
        return;
    };
    let _ = client_read.set_read_timeout(Some(idle));
    let _ = remote_read.set_read_timeout(Some(idle));
    // Пишущая сторона тоже не должна висеть вечно, если получатель перестал читать.
    let _ = client.set_write_timeout(Some(idle));
    let _ = remote.set_write_timeout(Some(idle));
    let start = Instant::now();
    let last = AtomicU64::new(0);
    let copy = |reader: &mut TcpStream, writer: &mut TcpStream| {
        let idle_ms = idle.as_millis() as u64;
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => {
                    last.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
                    if writer.write_all(&buffer[..size]).is_err() {
                        break;
                    }
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    let since = (start.elapsed().as_millis() as u64)
                        .saturating_sub(last.load(Ordering::Relaxed));
                    if since >= idle_ms {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = writer.shutdown(std::net::Shutdown::Write);
    };
    std::thread::scope(|scope| {
        let client_to_remote = scope.spawn(|| copy(&mut client_read, &mut remote_write));
        copy(&mut remote_read, &mut client_write);
        let _ = client_to_remote.join();
    });
}

/// Убирает из заголовка клиента hop-by-hop строки и `Proxy-Authorization`.
fn without_connection_headers(rest: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(rest);
    let mut listed: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            if name == "connection" || name == "proxy-connection" {
                listed.extend(
                    value
                        .split(',')
                        .map(|token| token.trim().to_ascii_lowercase())
                        .filter(|token| !token.is_empty()),
                );
            }
        }
    }
    let mut out = String::new();
    for line in text.lines() {
        let name = line
            .split_once(':')
            .map(|(name, _)| name.trim().to_ascii_lowercase());
        if let Some(name) = name {
            let hop_by_hop = matches!(
                name.as_str(),
                "connection"
                    | "proxy-connection"
                    | "keep-alive"
                    | "te"
                    | "trailer"
                    | "upgrade"
                    | "proxy-authorization"
            );
            if hop_by_hop || listed.contains(&name) {
                continue;
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.into_bytes()
}

/// Чем закончился запрос.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Ответ отправлен, соединение отработано.
    Done,
    /// Нет связи с целью, таймаут или обрыв.
    BadGateway,
    /// Вышестоящий прокси отказал с таким кодом.
    Refused(String),
}

/// `GET /proxy.pac`: файл с диска; если не читается — пустое тело.
fn serve_pac(client: &mut TcpStream, pac_path: &Path) {
    let body = std::fs::read(pac_path).unwrap_or_default();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = client.write_all(head.as_bytes());
    let _ = client.write_all(&body);
}

/// Один запрос клиента.
fn handle(mut client: TcpStream, log: &Log, settings: &Settings) {
    let _ = client.set_read_timeout(Some(HEAD_TIMEOUT));
    let Ok((head, rest)) = read_head(&mut client, HEAD_LIMIT) else {
        return;
    };
    let Some((target, version)) = parse_target(&head) else {
        let _ = client.write_all(BAD_REQUEST.as_bytes());
        return;
    };

    let outcome = match target {
        Target::Pac => {
            serve_pac(&mut client, settings.pac_path);
            return;
        }
        Target::Connect { host, port } => match settings.routing.upstream_for(&host) {
            Some(saved) => tunnel_via_proxy(&mut client, &saved, &host, port, &rest, log),
            None => tunnel_direct(&mut client, &host, port, &rest),
        },
        Target::Plain { method, host, port, path } => {
            let (line, header) = split_head(&head);
            match settings.routing.upstream_for(&host) {
                Some(saved) => {
                    // Через SOCKS5 соединение идёт прямо к origin-серверу — нужна origin-form строка.
                    let line = match saved.protocol {
                        ProxyProtocol::Socks5 => format!("{method} {path} {version}"),
                        ProxyProtocol::Http => line,
                    };
                    plain_via_proxy(&mut client, &saved, &host, port, &line, &header, &rest, log)
                }
                None => plain_direct(&mut client, &host, port, &method, &path, &version, &header, &rest),
            }
        }
    };
    let answer = match outcome {
        Outcome::Done => return,
        Outcome::BadGateway => BAD_GATEWAY.to_owned(),
        Outcome::Refused(code) => format!(
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\nX-Relay-Upstream: {code}\r\n\r\n"
        ),
    };
    let _ = client.write_all(answer.as_bytes());
}

/// `CONNECT` через вышестоящий прокси.
fn tunnel_via_proxy(client: &mut TcpStream, saved: &Proxy, host: &str, port: u16, rest: &[u8], log: &Log) -> Outcome {
    let (mut upstream, tail): (TcpStream, Vec<u8>) = match saved.protocol {
        ProxyProtocol::Socks5 => match socks5_connect(saved, host, port, UPSTREAM_TIMEOUT) {
            Ok(stream) => (stream, Vec::new()),
            Err(err) => {
                log(&format!("CONNECT {host}:{port} — {}", err.note));
                return Outcome::BadGateway;
            }
        },
        ProxyProtocol::Http => {
            let mut upstream = match connect_with_timeout(&saved.host, saved.port, UPSTREAM_TIMEOUT) {
                Ok(stream) => stream,
                Err(err) => {
                    log(&format!("нет связи с прокси {}:{} — {err}", saved.host, saved.port));
                    return Outcome::BadGateway;
                }
            };
            let _ = upstream.set_write_timeout(Some(UPSTREAM_TIMEOUT));

            let mut request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
            if let Some(header) = proxy::auth_header(saved) {
                request.push_str("Proxy-Authorization: ");
                request.push_str(&header);
                request.push_str("\r\n");
            }
            request.push_str("Proxy-Connection: Keep-Alive\r\n\r\n");
            if upstream.write_all(request.as_bytes()).is_err() {
                return Outcome::BadGateway;
            }

            // Ответ вышестоящего ждём 20 с.
            let _ = upstream.set_read_timeout(Some(UPSTREAM_TIMEOUT));
            let Ok((answer, tail)) = read_head(&mut upstream, HEAD_LIMIT) else {
                log(&format!("CONNECT {host}:{port} — прокси не ответил"));
                return Outcome::BadGateway;
            };
            let line = first_line(&answer);
            let code = line.split_whitespace().nth(1).unwrap_or("");
            if code != "200" {
                log(&format!("CONNECT {host}:{port} — прокси отказал: {line}"));
                return Outcome::Refused(code.to_owned());
            }
            (upstream, tail)
        }
    };
    log(&format!("CONNECT {host}:{port}"));
    let ok = format!("HTTP/1.1 200 Connection Established\r\n{AGENT}\r\n\r\n");
    if client.write_all(ok.as_bytes()).is_err()
        || upstream.write_all(rest).is_err()
        || client.write_all(&tail).is_err()
    {
        return Outcome::Done;
    }
    pipe(client, &mut upstream);
    Outcome::Done
}

/// Обычный запрос через вышестоящий прокси: заголовок клиента + авторизация + `Connection: close`.
#[allow(clippy::too_many_arguments)]
fn plain_via_proxy(
    client: &mut TcpStream,
    saved: &Proxy,
    host: &str,
    port: u16,
    line: &str,
    header: &[u8],
    rest: &[u8],
    log: &Log,
) -> Outcome {
    let (mut upstream, via_http) = match saved.protocol {
        ProxyProtocol::Socks5 => match socks5_connect(saved, host, port, UPSTREAM_TIMEOUT) {
            Ok(stream) => (stream, false),
            Err(err) => {
                log(&format!("HTTP {host}:{port} — {}", err.note));
                return Outcome::BadGateway;
            }
        },
        ProxyProtocol::Http => match connect_with_timeout(&saved.host, saved.port, UPSTREAM_TIMEOUT) {
            Ok(stream) => (stream, true),
            Err(err) => {
                log(&format!("нет связи с прокси {}:{} — {err}", saved.host, saved.port));
                return Outcome::BadGateway;
            }
        },
    };
    let _ = upstream.set_write_timeout(Some(UPSTREAM_TIMEOUT));
    let mut request = format!("{line}\r\n");
    request.push_str(&String::from_utf8_lossy(&without_connection_headers(header)));
    if via_http && let Some(header) = proxy::auth_header(saved) {
        request.push_str("Proxy-Authorization: ");
        request.push_str(&header);
        request.push_str("\r\n");
    }
    request.push_str("Connection: close\r\n\r\n");
    if upstream.write_all(request.as_bytes()).is_err() || upstream.write_all(rest).is_err() {
        return Outcome::BadGateway;
    }
    log(&format!("HTTP {host}:{port}"));
    pipe(client, &mut upstream);
    Outcome::Done
}

/// `CONNECT` напрямую.
fn tunnel_direct(client: &mut TcpStream, host: &str, port: u16, rest: &[u8]) -> Outcome {
    let Ok(mut remote) = connect_with_timeout(host, port, DIRECT_TIMEOUT) else {
        return Outcome::BadGateway;
    };
    if client.write_all(OK_DIRECT.as_bytes()).is_err() || remote.write_all(rest).is_err() {
        return Outcome::Done;
    }
    pipe(client, &mut remote);
    Outcome::Done
}

/// Обычный запрос напрямую: запрос собирается заново — `{метод} {путь} {версия}`,
/// заголовки клиента и `Connection: close` (адрес из первой строки уходит в `Host`).
#[allow(clippy::too_many_arguments)]
fn plain_direct(
    client: &mut TcpStream,
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    version: &str,
    header: &[u8],
    rest: &[u8],
) -> Outcome {
    let Ok(mut remote) = connect_with_timeout(host, port, DIRECT_TIMEOUT) else {
        return Outcome::BadGateway;
    };
    let mut request = format!("{method} {path} {version}\r\n");
    request.push_str(&String::from_utf8_lossy(&without_connection_headers(header)));
    request.push_str("Connection: close\r\n\r\n");
    if remote.write_all(request.as_bytes()).is_err() || remote.write_all(rest).is_err() {
        return Outcome::BadGateway;
    }
    pipe(client, &mut remote);
    Outcome::Done
}

fn try_reserve_connection(active: &AtomicUsize, max: usize) -> bool {
    active
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
            (count < max).then_some(count + 1)
        })
        .is_ok()
}

/// Слушает порт; каждое соединение обслуживается в отдельном потоке со свежими настройками.
fn listen(listener: TcpListener, log: Log, load: Loader) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if !try_reserve_connection(&ACTIVE_CONNECTIONS, MAX_CONNECTIONS) {
                    let mut stream = stream;
                    let _ = stream.write_all(TOO_MANY.as_bytes());
                    log("слишком много соединений");
                    continue;
                }
                let (log, load) = (Arc::clone(&log), Arc::clone(&load));
                std::thread::spawn(move || {
                    struct ActiveGuard;
                    impl Drop for ActiveGuard {
                        fn drop(&mut self) {
                            ACTIVE_CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    let _guard = ActiveGuard;
                    let _ = stream.set_nodelay(true);
                    let (routing, pac_path) = load();
                    handle(stream, &log, &Settings { routing: &routing, pac_path: &pac_path });
                });
            }
            Err(err) => log(&format!("не принять соединение: {err}")),
        }
    }
}

fn file_log(name: &'static str) -> Log {
    Arc::new(move |message| service::log_to(name, message))
}

static ROUTING_CACHE: RwLock<Option<(Option<SystemTime>, Arc<CompiledRouting>)>> = RwLock::new(None);

fn routing_for(
    cache: &RwLock<Option<(Option<SystemTime>, Arc<CompiledRouting>)>>,
    path: &Path,
) -> Arc<CompiledRouting> {
    let mtime = std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    if let Ok(cache) = cache.read()
        && let Some((cached_mtime, routing)) = cache.as_ref()
        && *cached_mtime == mtime
    {
        return Arc::clone(routing);
    }
    let routing = Arc::new(CompiledRouting::new(config::load_from(path).unwrap_or_default()));
    if let Ok(mut cache) = cache.write() {
        *cache = Some((mtime, Arc::clone(&routing)));
    }
    routing
}

fn cached_routing() -> Arc<CompiledRouting> {
    routing_for(&ROUTING_CACHE, &config::config_path())
}

fn settings_from_disk() -> (Arc<CompiledRouting>, PathBuf) {
    (cached_routing(), service::pac_path())
}

/// `relay-service`: служба под launchd.
pub fn service_main() -> i32 {
    let config = config::load().unwrap_or_default();
    let port = config.port();
    let needs_env = config.routed.iter().any(|id| service::ENV_APPS.contains(&id.as_str()));
    // Переменные launchd трогаем, только когда служба запущена через «применить» (порт уже выбран).
    if needs_env || config.service_port.is_some() {
        service::sync_launchd_env(needs_env, port, None);
    }
    let _ = service::write_pac(port);

    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            service::log_to("service", &format!("служба: релей 127.0.0.1:{port}"));
            listen(listener, file_log("service"), Arc::new(settings_from_disk));
            0
        }
        Err(_) => {
            service::log_to("service", &format!("порт {port} занят — служба уже работает или порт чужой"));
            1
        }
    }
}

/// `relay [порт]`: разовый релей в этом процессе, до 12 портов подряд.
pub fn cli_main(start: Option<u16>) -> i32 {
    let first = start.unwrap_or(CLI_PORT);
    let last = first.saturating_add(CLI_TRIES);
    for port in first..last {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            println!("релей 127.0.0.1:{port} → 127.0.0.1:{port}");
            service::log_to("relay-cli", &format!("релей 127.0.0.1:{port} → 127.0.0.1:{port}"));
            listen(listener, file_log("relay-cli"), Arc::new(settings_from_disk));
            return 0;
        }
    }
    eprintln!("не нашлось свободного порта для релея");
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Mutex;

    fn head(line: &str) -> Vec<u8> {
        format!("{line}\r\nHost: example.com\r\n\r\n").into_bytes()
    }

    #[test]
    fn parses_requests() {
        assert_eq!(parse_target(&head("GET /proxy.pac HTTP/1.1")).map(|(t, _)| t), Some(Target::Pac));
        assert_eq!(parse_target(&head("get /proxy.pac?x HTTP/1.1")).map(|(t, _)| t), Some(Target::Pac));
        assert_eq!(
            parse_target(&head("CONNECT api.openai.com:443 HTTP/1.1")).map(|(t, _)| t),
            Some(Target::Connect {
                host: "api.openai.com".into(),
                port: 443
            })
        );
        assert_eq!(
            parse_target(&head("CONNECT [::1]:8443 HTTP/1.1")).map(|(t, _)| t),
            Some(Target::Connect {
                host: "::1".into(),
                port: 8443
            })
        );
        assert_eq!(
            parse_target(&head("GET http://example.org:8080/a/b?c=d HTTP/1.0")),
            Some((
                Target::Plain {
                    method: "GET".into(),
                    host: "example.org".into(),
                    port: 8080,
                    path: "/a/b?c=d".into()
                },
                "HTTP/1.0".to_owned()
            ))
        );
        assert_eq!(
            parse_target(&head("GET http://claude.ai/login HTTP/1.1")).map(|(t, _)| t),
            Some(Target::Plain {
                method: "GET".into(),
                host: "claude.ai".into(),
                port: 80,
                path: "/login".into()
            }),
            "без порта подставляется 80"
        );
        assert_eq!(
            parse_target(&head("GET http://[::1]/path HTTP/1.1")).map(|(t, _)| t),
            Some(Target::Plain {
                method: "GET".into(),
                host: "::1".into(),
                port: 80,
                path: "/path".into()
            }),
            "IPv6 в скобках без порта"
        );
        assert_eq!(
            parse_target(&head("GET http://[::1]:8080/path HTTP/1.1")).map(|(t, _)| t),
            Some(Target::Plain {
                method: "GET".into(),
                host: "::1".into(),
                port: 8080,
                path: "/path".into()
            }),
            "IPv6 в скобках с портом"
        );
    }

    #[test]
    fn parse_target_is_total_on_arbitrary_bytes() {
        use proptest::prelude::*;
        proptest!(|(bytes in prop::collection::vec(any::<u8>(), 0..80))| {
            if let Some((target, _)) = parse_target(&bytes) {
                match target {
                    Target::Pac => {}
                    Target::Connect { host, .. } => prop_assert!(!host.is_empty()),
                    Target::Plain { host, port, path, .. } => {
                        prop_assert!(!host.is_empty());
                        prop_assert!(port >= 1);
                        prop_assert!(path.starts_with('/'));
                    }
                }
            }
        });
    }

    #[test]
    fn parse_target_roundtrips_safe_requests() {
        use proptest::prelude::*;
        proptest!(|(
            host in "[a-z0-9][a-z0-9.-]{0,18}[a-z0-9]",
            port in 1u16..=65535,
            method in prop::sample::select(vec!["GET", "POST", "PUT"]),
            path in "/[a-zA-Z0-9._/-]{0,20}",
        )| {
            let connect = format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n");
            prop_assert_eq!(
                parse_target(connect.as_bytes()).map(|(target, _)| target),
                Some(Target::Connect { host: host.clone(), port })
            );
            let plain = format!("{method} http://{host}:{port}{path} HTTP/1.1\r\n\r\n");
            prop_assert_eq!(
                parse_target(plain.as_bytes()).map(|(target, _)| target),
                Some(Target::Plain {
                    method: method.to_owned(),
                    host,
                    port,
                    path,
                })
            );
        });
    }

    #[test]
    fn rejects_bad_requests() {
        assert!(parse_target(&head("GET /index.html HTTP/1.1")).is_none());
        assert!(parse_target(&head("CONNECT example.com HTTP/1.1")).is_none());
        assert!(parse_target(&head("CONNECT example.com:notaport HTTP/1.1")).is_none());
        assert!(parse_target(&head("GET https://example.com/ HTTP/1.1")).is_none());
        assert!(parse_target(&head("GET http://example.com/ HTTP/1.1 extra")).is_none());
        assert!(parse_target(&head("GET http://example.com/")).is_none(), "слов не три, а два");
        assert!(parse_target(&head("GET http://example.com:/path HTTP/1.1")).is_none());
        assert!(parse_target(&head("GET http://[::1/path HTTP/1.1")).is_none());
        assert!(parse_target(&head("GET http://[::1]:/path HTTP/1.1")).is_none());
        assert!(parse_target(b"NONSENSE\r\n\r\n").is_none());
    }

    #[test]
    fn head_ends_at_blank_line() {
        let buffer = b"CONNECT a.b:1 HTTP/1.1\r\nHost: a.b:1\r\n\r\nTAIL";
        assert_eq!(find_end(buffer), Some(35), "граница начинается с конца строки Host");
        assert_eq!(find_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
    }

    #[test]
    fn strips_connection_headers() {
        let rest = b"Host: x\r\nConnection: keep-alive, X-Hop\r\nProxy-Connection: keep-alive\r\nKeep-Alive: timeout=5\r\nTE: trailers\r\nProxy-Authorization: Basic xx\r\nX-Hop: 1\r\nAccept: */*\r\n";
        let text = String::from_utf8(without_connection_headers(rest)).unwrap();
        assert_eq!(text, "Host: x\r\nAccept: */*\r\n");
    }

    #[test]
    fn pipe_keeps_a_one_way_stream_alive_while_the_other_side_is_quiet() {
        let client_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client_addr = client_listener.local_addr().unwrap();
        let remote_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let remote_addr = remote_listener.local_addr().unwrap();
        let client_app = TcpStream::connect(client_addr).unwrap();
        let mut client_relay = client_listener.accept().unwrap().0;
        let mut remote_relay = TcpStream::connect(remote_addr).unwrap();
        let mut remote_app = remote_listener.accept().unwrap().0;
        remote_app
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();

        let idle = Duration::from_secs(1);
        let (done, finished) = mpsc::channel();
        let pipe_thread = std::thread::spawn(move || {
            pipe_with_idle(&mut client_relay, &mut remote_relay, idle);
            let _ = done.send(());
        });

        let mut writer = remote_app.try_clone().unwrap();
        let mut reader = client_app.try_clone().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let receiver = std::thread::spawn(move || {
            let mut got = Vec::new();
            let mut buffer = [0u8; 64];
            while got.len() < 6 {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => got.extend_from_slice(&buffer[..size]),
                    Err(_) => break,
                }
            }
            got
        });

        for index in 0..6u8 {
            std::thread::sleep(Duration::from_millis(90));
            writer.write_all(&[b'0' + index]).unwrap();
            let mut probe = [0u8; 1];
            assert!(
                matches!(
                    remote_app.read(&mut probe),
                    Err(ref err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        )
                ),
                "релей не должен закрывать сторону клиента, пока сервер шлёт данные"
            );
        }
        assert_eq!(receiver.join().unwrap(), b"012345");
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("после тишины соединение закрывается");
        pipe_thread.join().unwrap();
    }

    #[test]
    fn routing_follows_routed_domains_and_needs_a_proxy() {
        let mut config = Config::default();
        assert!(upstream_for("api.openai.com", &config).is_none(), "без прокси всё идёт напрямую");
        config.proxy = Some(Proxy {
            host: "127.0.0.1".into(),
            port: 1,
            user: None,
            pass: None,

            ..Proxy::default()
        });
        assert!(upstream_for("api.openai.com", &config).is_none(), "программа не включена");
        config.routed = vec!["codex".into()];
        assert!(upstream_for("api.openai.com", &config).is_some());
        assert!(upstream_for("API.OPENAI.COM", &config).is_some(), "регистр не важен");
        assert!(upstream_for("openai.com", &config).is_some(), "сам домен");
        assert!(upstream_for("notopenai.com", &config).is_none(), "суффикс должен быть через точку");
        assert!(upstream_for("claude.ai", &config).is_none(), "другая программа не включена");

    }

    // ---------- проверка релея на подставных серверах ----------

    /// Подставной сервер: читает до конца ввода, отвечает `answer` и повторяет принятое.
    fn echo_server(answer: &'static str) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let mut writer = stream.try_clone().unwrap();
                    let mut stream = stream;
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut text = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let _ = writer.write_all(answer.as_bytes());
                    while let Ok(size) = stream.read(&mut chunk) {
                        if size == 0 {
                            break;
                        }
                        text.extend_from_slice(&chunk[..size]);
                        let _ = writer.write_all(&chunk[..size]);
                    }
                    let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
                });
            }
        });
        (port, rx)
    }

    struct Relay {
        port: u16,
        log: Arc<Mutex<Vec<String>>>,
        pac_path: PathBuf,
    }

    /// Релей с настройками: прокси `upstream`, включена программа `routed`.
    fn start_relay(upstream: Option<Proxy>, routed: &[&str], pac: &str) -> Relay {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-test-pac-{}-{index}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pac_path = dir.join("proxy.pac");
        std::fs::write(&pac_path, pac).unwrap();
        let config = Config {
            proxy: upstream,
            routed: routed.iter().map(|id| (*id).to_owned()).collect(),
            service_port: None,

            profiles: Vec::new(),
            active_profile_id: None,
        };
        let routing = Arc::new(CompiledRouting::new(config));
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let log = Arc::clone(&log);
            let log: Log = Arc::new(move |message| {
                log.lock().unwrap().push(message.to_owned());
            });
            log
        };
        let own_pac = pac_path.clone();
        std::thread::spawn(move || {
            listen(
                listener,
                sink,
                Arc::new(move || (Arc::clone(&routing), pac_path.clone())),
            )
        });
        Relay { port, log, pac_path: own_pac }
    }

    /// Отправляет запрос релею, закрывает вывод и читает всё до конца.
    fn exchange(port: u16, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[test]
    fn relay_answers_bad_requests_and_pac() {
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: 1,
            user: None,
            pass: None,

            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["codex"], "function FindProxyForURL() {}\n");

        // PAC-файл отдаётся с тем же заголовком.
        let body = "function FindProxyForURL() {}\n";
        let pac = exchange(
            relay.port,
            b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        let expected = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(pac, expected);

        // Неверный запрос — 400 тем же текстом.
        assert_eq!(exchange(relay.port, b"NONSENSE\r\n\r\n"), BAD_REQUEST);

        // Адрес включённой программы, а прокси недоступен — 502 и строка в журнале.
        assert_eq!(
            exchange(
                relay.port,
                b"CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n\r\n"
            ),
            BAD_GATEWAY
        );
        assert!(relay.log.lock().unwrap().iter().any(|line| line.starts_with("нет связи с прокси 127.0.0.1:1")));
    }

    #[test]
    fn relay_sends_listed_hosts_through_the_upstream_with_login() {
        let (upstream_port, seen) = echo_server("HTTP/1.1 200 Connection Established\r\n\r\n");
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: upstream_port,
            user: Some("user".into()),
            pass: Some("pass".into()),

            ..Proxy::default()
        };
        let auth = proxy::auth_header(&upstream).unwrap();
        let relay = start_relay(Some(upstream), &["codex"], "");

        let answer = exchange(
            relay.port,
            b"CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n\r\nPAYLOAD",
        );
        // Клиенту — 200 с именем программы, затем байты от прокси.
        assert!(answer.starts_with("HTTP/1.1 200 Connection Established\r\nProxy-Agent: ai-apps-proxy\r\n\r\n"), "{answer}");
        assert!(answer.ends_with("PAYLOAD"), "{answer}");

        // Вышестоящему ушло: CONNECT, Host, авторизация, Proxy-Connection — и хвост запроса.
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n"), "{request}");
        assert!(request.contains(&format!("Proxy-Authorization: {auth}\r\n")), "{request}");
        assert!(request.ends_with("Proxy-Connection: Keep-Alive\r\n\r\nPAYLOAD"), "{request}");
        assert!(relay.log.lock().unwrap().iter().any(|line| line == "CONNECT api.openai.com:443"));

        // Список доменов включённой программы: и поддомен тоже через прокси.
        exchange(relay.port, b"CONNECT chatgpt.com:443 HTTP/1.1\r\nHost: chatgpt.com:443\r\n\r\n");
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("CONNECT chatgpt.com:443 HTTP/1.1"), "{request}");

        // Обычный запрос через прокси тоже получает полное имя заголовка авторизации.
        exchange(relay.port, b"GET http://openai.com/v1/models HTTP/1.1\r\nHost: openai.com\r\n\r\n");
        let request = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET http://openai.com/v1/models HTTP/1.1\r\n"), "{request}");
        assert!(request.contains(&format!("Proxy-Authorization: {auth}\r\n")), "{request}");
        assert!(!request.contains("Proxy-Connection:"), "{request}");
    }

    #[test]
    fn relay_reports_an_upstream_refusal() {
        let (upstream_port, _seen) = echo_server("HTTP/1.1 407 Proxy Authentication Required\r\n\r\n");
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: upstream_port,
            user: None,
            pass: None,

            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["claude-desktop"], "");
        let answer = exchange(relay.port, b"CONNECT claude.ai:443 HTTP/1.1\r\nHost: claude.ai:443\r\n\r\n");
        assert_eq!(
            answer,
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\nX-Relay-Upstream: 407\r\n\r\n"
        );
        assert!(relay.log.lock().unwrap().iter().any(|line| line.contains("прокси отказал: HTTP/1.1 407")));
    }

    #[test]
    fn relay_passes_other_hosts_directly() {
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: 1,
            user: None,
            pass: None,

            ..Proxy::default()
        };
        let (destination, seen) = echo_server("");
        let relay = start_relay(Some(upstream), &["codex"], "");

        // CONNECT напрямую: 200 без имени программы, дальше байты идут как есть.
        let target = format!("CONNECT 127.0.0.1:{destination} HTTP/1.1\r\nHost: 127.0.0.1:{destination}\r\n\r\nPING");
        let answer = exchange(relay.port, target.as_bytes());
        assert!(answer.starts_with(OK_DIRECT), "{answer}");
        assert!(answer.ends_with("PING"), "{answer}");
        assert!(relay.log.lock().unwrap().is_empty(), "напрямую в журнал ничего не пишется");

        // Обычный запрос напрямую: путь вместо адреса, одна строка Connection: close.
        let request = format!(
            "GET http://127.0.0.1:{destination}/page HTTP/1.1\r\nHost: 127.0.0.1:{destination}\r\nConnection: keep-alive\r\n\r\n"
        );
        let answer = exchange(relay.port, request.as_bytes());
        // Первое сообщение подставного сервера — хвост первого (туннельного) запроса.
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)).unwrap(), "PING");
        let seen = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(seen.starts_with(&format!("GET /page HTTP/1.1\r\nHost: 127.0.0.1:{destination}\r\n")), "{seen}");
        assert!(seen.ends_with("Connection: close\r\n\r\n"), "{seen}");
        assert_eq!(seen.matches("onnection:").count(), 1, "только наша строка Connection: {seen}");
        assert_eq!(answer, seen, "ответ цели пересылается клиенту как есть");

        // Адреса включённой программы при этом идут через прокси.
        assert_eq!(
            exchange(relay.port, b"CONNECT oaistatic.com:443 HTTP/1.1\r\nHost: oaistatic.com:443\r\n\r\n"),
            BAD_GATEWAY
        );
    }

    #[test]
    fn relay_forwards_plain_requests_to_the_upstream() {
        let (upstream_port, seen) = echo_server("");
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: upstream_port,
            user: None,
            pass: None,

            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["codex"], "");
        let request = "GET http://openai.com:80/v1/models HTTP/1.1\r\nHost: openai.com\r\nConnection: keep-alive\r\n\r\n";
        let answer = exchange(relay.port, request.as_bytes());
        let seen = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(seen.starts_with("GET http://openai.com:80/v1/models HTTP/1.1\r\nHost: openai.com\r\n"), "{seen}");
        assert!(seen.ends_with("Connection: close\r\n\r\n"), "{seen}");
        assert_eq!(answer, seen);
        assert!(relay.log.lock().unwrap().iter().any(|line| line == "HTTP openai.com:80"));
    }

    #[test]
    fn socks5_connect_negotiates_no_auth_and_auth() {
        // Сервер без авторизации: выбирает 0x00 и отвечает на CONNECT доменом.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut greeting = [0u8; 3];
            stream.read_exact(&mut greeting).unwrap();
            stream.write_all(&[0x05, 0x00]).unwrap();
            let mut head = [0u8; 5];
            stream.read_exact(&mut head).unwrap();
            let len = head[4] as usize;
            let mut rest = vec![0u8; len + 2];
            stream.read_exact(&mut rest).unwrap();
            let _ = tx.send((greeting.to_vec(), [&head[..], &rest[..]].concat()));
            stream.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80]).unwrap();
            let mut ping = [0u8; 4];
            stream.read_exact(&mut ping).unwrap();
            stream.write_all(b"PONG").unwrap();
        });
        let proxy = Proxy { host: "127.0.0.1".into(), port, ..Proxy::default() };
        let mut stream = socks5_connect(&proxy, "api.openai.com", 443, Duration::from_secs(5)).unwrap();
        let (greeting, request) = rx.recv().unwrap();
        assert_eq!(greeting, vec![0x05, 0x01, 0x00]);
        assert_eq!(&request[..4], &[0x05, 0x01, 0x00, 0x03]);
        assert!(request.windows(14).any(|window| window == b"api.openai.com"));
        assert_eq!(&request[request.len() - 2..], &443u16.to_be_bytes());
        stream.write_all(b"PING").unwrap();
        let mut pong = [0u8; 4];
        stream.read_exact(&mut pong).unwrap();
        assert_eq!(&pong, b"PONG");

        // Сервер требует логин и пароль, но отклоняет их.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut greeting = [0u8; 4];
            stream.read_exact(&mut greeting).unwrap();
            stream.write_all(&[0x05, 0x02]).unwrap();
            let mut auth = [0u8; 5];
            stream.read_exact(&mut auth).unwrap();
            stream.write_all(&[0x01, 0x01]).unwrap();
        });
        let proxy = Proxy {
            host: "127.0.0.1".into(),
            port,
            user: Some("u".into()),
            pass: Some("p".into()),
            ..Proxy::default()
        };
        let err = socks5_connect(&proxy, "api.openai.com", 443, Duration::from_secs(5)).unwrap_err();
        assert_eq!(err.kind, SocksErrorKind::Auth);
    }

    /// Подставной SOCKS5-прокси без авторизации: принимает CONNECT и соединяет с локальным origin.
    fn socks5_server(origin_port: u16) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut greeting = [0u8; 2];
                    if stream.read_exact(&mut greeting).is_err() {
                        return;
                    }
                    let mut methods = vec![0u8; greeting[1] as usize];
                    if stream.read_exact(&mut methods).is_err() || stream.write_all(&[0x05, 0x00]).is_err() {
                        return;
                    }
                    let mut head = [0u8; 4];
                    if stream.read_exact(&mut head).is_err() {
                        return;
                    }
                    let host = match head[3] {
                        0x01 => {
                            let mut ip = [0u8; 4];
                            if stream.read_exact(&mut ip).is_err() {
                                return;
                            }
                            format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
                        }
                        0x04 => {
                            let mut ip = [0u8; 16];
                            if stream.read_exact(&mut ip).is_err() {
                                return;
                            }
                            "ipv6".to_owned()
                        }
                        0x03 => {
                            let mut len = [0u8; 1];
                            if stream.read_exact(&mut len).is_err() {
                                return;
                            }
                            let mut name = vec![0u8; len[0] as usize];
                            if stream.read_exact(&mut name).is_err() {
                                return;
                            }
                            String::from_utf8_lossy(&name).into_owned()
                        }
                        _ => return,
                    };
                    let mut port_bytes = [0u8; 2];
                    if stream.read_exact(&mut port_bytes).is_err() {
                        return;
                    }
                    let target_port = u16::from_be_bytes(port_bytes);
                    let _ = tx.send(format!("{host}:{target_port}"));
                    let Ok(mut origin) = TcpStream::connect(("127.0.0.1", origin_port)) else {
                        let _ = stream.write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
                        return;
                    };
                    if stream.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0]).is_err() {
                        return;
                    }
                    let (Ok(mut client_read), Ok(mut origin_write)) = (stream.try_clone(), origin.try_clone()) else {
                        return;
                    };
                    let forward = std::thread::spawn(move || {
                        let _ = std::io::copy(&mut client_read, &mut origin_write);
                        let _ = origin_write.shutdown(std::net::Shutdown::Write);
                    });
                    let _ = std::io::copy(&mut origin, &mut stream);
                    let _ = forward.join();
                });
            }
        });
        (port, rx)
    }

    #[test]
    fn relay_tunnels_and_forwards_plain_through_socks5() {
        let (origin_port, origin_seen) = echo_server("");
        let (socks_port, socks_seen) = socks5_server(origin_port);
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: socks_port,
            protocol: ProxyProtocol::Socks5,
            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["codex"], "");

        let answer = exchange(
            relay.port,
            b"CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n\r\nPAYLOAD",
        );
        assert!(answer.starts_with("HTTP/1.1 200 Connection Established\r\nProxy-Agent: ai-apps-proxy\r\n\r\n"), "{answer}");
        assert!(answer.ends_with("PAYLOAD"), "{answer}");
        assert_eq!(socks_seen.recv_timeout(Duration::from_secs(5)).unwrap(), "api.openai.com:443");
        assert_eq!(origin_seen.recv_timeout(Duration::from_secs(5)).unwrap(), "PAYLOAD");

        // Обычный HTTP через SOCKS5 уходит origin-серверу в origin-form, без авторизации прокси.
        let answer = exchange(
            relay.port,
            b"GET http://openai.com:80/v1/models HTTP/1.1\r\nHost: openai.com\r\n\r\n",
        );
        assert_eq!(socks_seen.recv_timeout(Duration::from_secs(5)).unwrap(), "openai.com:80");
        let seen = origin_seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(seen.starts_with("GET /v1/models HTTP/1.1\r\nHost: openai.com\r\n"), "{seen}");
        assert!(!seen.contains("Proxy-Authorization"), "{seen}");
        assert_eq!(answer, seen);
    }

    #[test]
    fn pac_is_served_empty_when_missing() {
        let relay = start_relay(None, &[], "");
        // Убираем файл PAC: релей должен ответить 200 с пустым телом.
        std::fs::remove_file(&relay.pac_path).unwrap();
        let answer = exchange(relay.port, b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.contains("Content-Length: 0\r\n"), "{answer}");
    }

    #[test]
    fn head_reading_handles_fragments_and_enforces_the_limit() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();

        // Заголовок приходит кусками вместе с началом тела после пустой строки.
        let mut writer = TcpStream::connect(addr).unwrap();
        let (mut reader, _) = listener.accept().unwrap();
        let sender = std::thread::spawn(move || {
            writer.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            writer.write_all(b"\r\nTAIL").unwrap();
        });
        let (head, rest) = read_head(&mut reader, 1024).unwrap();
        sender.join().unwrap();
        assert_eq!(head, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(rest, b"TAIL");

        // Без конца заголовка и с концом за пределом лимита чтение отклоняется.
        for data in [vec![b'a'; 100], [vec![b'a'; 64], b"\r\n\r\n".to_vec()].concat()] {
            let mut writer = TcpStream::connect(addr).unwrap();
            let (mut reader, _) = listener.accept().unwrap();
            let sender = std::thread::spawn(move || {
                writer.write_all(&data).unwrap();
                writer.shutdown(std::net::Shutdown::Write).unwrap();
            });
            let error = read_head(&mut reader, 64).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            sender.join().unwrap();
        }
    }

    #[test]
    fn connection_limit_reservation_is_atomic() {
        let active = AtomicUsize::new(0);
        assert!(try_reserve_connection(&active, 2));
        assert!(try_reserve_connection(&active, 2));
        assert!(!try_reserve_connection(&active, 2));
        assert_eq!(active.load(Ordering::SeqCst), 2);
        active.fetch_sub(1, Ordering::SeqCst);
        assert!(try_reserve_connection(&active, 2));
        assert_eq!(active.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn dns_lookup_limit_rejects_and_releases_reservations() {
        let active = AtomicUsize::new(0);
        for _ in 0..MAX_DNS_LOOKUPS {
            assert!(try_reserve_connection(&active, MAX_DNS_LOOKUPS));
        }
        assert!(!try_reserve_connection(&active, MAX_DNS_LOOKUPS));
        assert_eq!(active.load(Ordering::SeqCst), MAX_DNS_LOOKUPS);
        active.fetch_sub(1, Ordering::SeqCst);
        assert!(try_reserve_connection(&active, MAX_DNS_LOOKUPS));
        assert_eq!(active.load(Ordering::SeqCst), MAX_DNS_LOOKUPS);
    }

    #[test]
    fn connect_with_timeout_resolves_both_ips_and_domains() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepts = std::thread::spawn(move || {
            for _ in 0..2 {
                let _ = listener.accept();
            }
        });
        assert!(connect_with_timeout("127.0.0.1", port, Duration::from_secs(2)).is_ok());
        assert!(connect_with_timeout("localhost", port, Duration::from_secs(2)).is_ok());
        accepts.join().unwrap();
    }

    #[test]
    fn routing_cache_reloads_after_the_config_file_changes() {
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-routing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let cache = RwLock::new(None);
        let config = Config {
            proxy: Some(Proxy {
                host: "127.0.0.1".into(),
                port: 1,
                ..Proxy::default()
            }),
            routed: vec!["codex".into()],
            ..Config::default()
        };
        config::save_to(&path, &config).unwrap();
        assert!(routing_for(&cache, &path).upstream_for("api.openai.com").is_some());

        std::thread::sleep(Duration::from_millis(20));
        let config = Config {
            routed: Vec::new(),
            ..config
        };
        config::save_to(&path, &config).unwrap();
        assert!(routing_for(&cache, &path).upstream_for("api.openai.com").is_none());

        std::fs::remove_file(&path).unwrap();
        assert!(routing_for(&cache, &path).upstream_for("api.openai.com").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Подставной SOCKS5-прокси для одного соединения.
    fn socks_server_with(script: impl FnOnce(TcpStream) + Send + 'static) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            script(stream);
        });
        port
    }

    #[test]
    fn socks5_auth_success_and_ipv4_ipv6_addresses() {
        // Логин и пароль приняты, цель — IPv4, в ответе связанный IPv6-адрес.
        let (tx, rx) = mpsc::channel();
        let port = socks_server_with(move |mut stream| {
            let mut greeting = [0u8; 4];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, [0x05, 0x02, 0x00, 0x02]);
            stream.write_all(&[0x05, 0x02]).unwrap();
            let mut auth = [0u8; 5];
            stream.read_exact(&mut auth).unwrap();
            assert_eq!(auth, [0x01, 0x01, b'u', 0x01, b'p']);
            stream.write_all(&[0x01, 0x00]).unwrap();
            let mut head = [0u8; 4];
            stream.read_exact(&mut head).unwrap();
            let mut rest = [0u8; 6];
            stream.read_exact(&mut rest).unwrap();
            let _ = tx.send((head, rest));
            let mut answer = vec![0x05, 0x00, 0x00, 0x04];
            answer.extend_from_slice(&[0u8; 16]);
            answer.extend_from_slice(&[0u8; 2]);
            stream.write_all(&answer).unwrap();
        });
        let proxy = Proxy {
            host: "127.0.0.1".into(),
            port,
            user: Some("u".into()),
            pass: Some("p".into()),
            ..Proxy::default()
        };
        socks5_connect(&proxy, "127.0.0.1", 443, Duration::from_secs(5)).unwrap();
        let (head, rest) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(head, [0x05, 0x01, 0x00, 0x01]);
        assert_eq!(rest[..4], [127, 0, 0, 1]);
        assert_eq!(&rest[4..], &443u16.to_be_bytes());

        // Цель — IPv6-адрес без авторизации.
        let (tx, rx) = mpsc::channel();
        let port = socks_server_with(move |mut stream| {
            let mut greeting = [0u8; 3];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, [0x05, 0x01, 0x00]);
            stream.write_all(&[0x05, 0x00]).unwrap();
            let mut head = [0u8; 4];
            stream.read_exact(&mut head).unwrap();
            let mut rest = [0u8; 18];
            stream.read_exact(&mut rest).unwrap();
            let _ = tx.send((head, rest));
            stream.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80]).unwrap();
        });
        let proxy = Proxy {
            host: "127.0.0.1".into(),
            port,
            ..Proxy::default()
        };
        socks5_connect(&proxy, "2001:db8::1", 8443, Duration::from_secs(5)).unwrap();
        let (head, rest) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(head, [0x05, 0x01, 0x00, 0x04]);
        assert_eq!(&rest[..16], &"2001:db8::1".parse::<std::net::Ipv6Addr>().unwrap().octets());
        assert_eq!(&rest[16..], &8443u16.to_be_bytes());
    }

    #[test]
    fn socks5_errors_are_classified() {
        struct Case {
            first_reply: Vec<u8>,
            after_request: Option<Vec<u8>>,
            kind: SocksErrorKind,
            note: &'static str,
        }
        let cases = [
            Case {
                first_reply: vec![0x05, 0xFF],
                after_request: None,
                kind: SocksErrorKind::Auth,
                note: "SOCKS-прокси не принял способ авторизации",
            },
            Case {
                first_reply: vec![0x05, 0x03],
                after_request: None,
                kind: SocksErrorKind::Unreachable,
                note: "SOCKS-прокси выбрал непонятный способ авторизации: 3",
            },
            Case {
                first_reply: vec![0x05, 0x00],
                after_request: Some(vec![0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0]),
                kind: SocksErrorKind::Refused,
                note: "SOCKS-прокси отказал: хост недоступен",
            },
            Case {
                first_reply: vec![0x05, 0x00],
                after_request: Some(vec![0x05, 0x00, 0x00, 0x09]),
                kind: SocksErrorKind::Unreachable,
                note: "Неожиданный тип адреса в ответе SOCKS-прокси",
            },
        ];
        for Case {
            first_reply,
            after_request,
            kind,
            note,
        } in cases
        {
            let port = socks_server_with(move |mut stream| {
                let mut greeting = [0u8; 3];
                stream.read_exact(&mut greeting).unwrap();
                stream.write_all(&first_reply).unwrap();
                if let Some(reply) = after_request {
                    let mut request = [0u8; 10];
                    stream.read_exact(&mut request).unwrap();
                    stream.write_all(&reply).unwrap();
                }
            });
            let proxy = Proxy {
                host: "127.0.0.1".into(),
                port,
                ..Proxy::default()
            };
            let error = socks5_connect(&proxy, "api.openai.com", 443, Duration::from_secs(5)).unwrap_err();
            assert_eq!(error.kind, kind);
            assert_eq!(error.note, note);
        }
    }

    #[test]
    fn relay_rejects_garbage_or_silent_upstream_reply() {
        let (upstream_port, _seen) = echo_server("garbage\r\n\r\n");
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: upstream_port,
            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["codex"], "");
        let answer = exchange(relay.port, b"CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n\r\n");
        assert_eq!(
            answer,
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\nX-Relay-Upstream: \r\n\r\n"
        );

        // Прокси принял соединение и молча закрыл его.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let silent_port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                drop(stream);
            }
        });
        let upstream = Proxy {
            host: "127.0.0.1".into(),
            port: silent_port,
            ..Proxy::default()
        };
        let relay = start_relay(Some(upstream), &["codex"], "");
        let answer = exchange(relay.port, b"CONNECT api.openai.com:443 HTTP/1.1\r\nHost: api.openai.com:443\r\n\r\n");
        assert_eq!(answer, BAD_GATEWAY);
        assert!(relay.log.lock().unwrap().iter().any(|line| line.contains("прокси не ответил")));
    }
}
