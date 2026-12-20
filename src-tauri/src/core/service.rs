//! Служба: локальный релей под launchd, PAC-файл, системная автонастройка прокси
//! и переменные окружения launchd.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::config::{self, APP_DIR_NAME};
use super::syscmd;

/// Метка LaunchAgent релея (своя, чтобы не мешать службам других программ).
pub const AGENT_LABEL: &str = "local.ai-apps-proxy.relay";

/// Ключ режима `relay-service`.
pub const SERVICE_ARG: &str = "relay-service";

/// Программы, ради которых в launchd ставятся переменные прокси.
pub const ENV_APPS: [&str; 3] = ["codex", "antigravity", "antigravity-ide"];

/// Переменные окружения прокси.
pub const PROXY_ENV: [&str; 4] = ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"];

/// Исключения для локальных адресов.
pub const NO_PROXY: &str = "localhost,127.0.0.1,::1";

const ENABLE_PROMPT: &str = "AIAppsProxy включает прокси для адресов Claude, ChatGPT и других программ.";
const DISABLE_PROMPT: &str = "AIAppsProxy возвращает настройки прокси, как было до включения.";

pub fn agent_path() -> PathBuf {
    config::home_dir().join("Library/LaunchAgents").join(format!("{AGENT_LABEL}.plist"))
}

/// Цель launchctl: `gui/<uid>/<метка>`.
pub fn agent_target() -> String {
    format!("gui/{}/{}", syscmd::uid(), AGENT_LABEL)
}

pub fn network_before_path() -> PathBuf {
    config::data_dir().join("network-before.tsv")
}

pub fn pac_path() -> PathBuf {
    config::data_dir().join("proxy.pac")
}

pub fn logs_dir() -> PathBuf {
    config::data_dir().join("logs")
}

/// Слушает ли кто-нибудь `127.0.0.1:<порт>`.
pub fn port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(stream) => {
            drop(stream);
            true
        }
        Err(_) => false,
    }
}

// ---------- networksetup ----------

/// Снимок настроек одной сетевой службы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceState {
    pub name: String,
    /// Адрес автонастройки (PAC); пусто, если его нет.
    pub auto_url: String,
    pub auto_enabled: bool,
    /// Включённые ручные прокси: (сервер, порт).
    pub manual: Vec<(String, String)>,
}

/// Имена служб из ответа `-listallnetworkservices`: строка-заголовок пропускается,
/// звёздочка перед именем (служба выключена) снимается.
pub fn parse_services(out: &str) -> Vec<String> {
    out.lines()
        .skip(1)
        .map(|line| line.trim_start_matches('*').trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// `URL:` и `Enabled:` из ответа `-getautoproxyurl`; `(null)` значит «адреса нет».
pub fn parse_auto_proxy(out: &str) -> (String, bool) {
    let mut url = String::new();
    let mut enabled = false;
    for line in out.lines() {
        if let Some(value) = line.strip_prefix("URL:") {
            let value = value.trim();
            url = if value == "(null)" { String::new() } else { value.to_owned() };
        } else if let Some(value) = line.strip_prefix("Enabled:") {
            enabled = value.trim() == "Yes";
        }
    }
    (url, enabled)
}

/// Включённый ручной прокси: (сервер, порт) из ответа `-getwebproxy`,
/// `-getsecurewebproxy` или `-getsocksfirewallproxy`; выключен — `None`.
pub fn parse_manual_proxy(out: &str) -> Option<(String, String)> {
    let mut enabled = false;
    let (mut server, mut port) = (String::new(), String::new());
    for line in out.lines() {
        if let Some(value) = line.strip_prefix("Enabled:") {
            enabled = value.trim() == "Yes";
        } else if let Some(value) = line.strip_prefix("Server:") {
            server = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("Port:") {
            port = value.trim().to_owned();
        }
    }
    enabled.then_some((server, port))
}

const MANUAL_KINDS: [&str; 3] = ["-getwebproxy", "-getsecurewebproxy", "-getsocksfirewallproxy"];

/// Имена сетевых служб; пусто — ошибка.
pub fn network_services() -> Result<Vec<String>, String> {
    let out = syscmd::networksetup(&["-listallnetworkservices"])?;
    let services = parse_services(&out);
    if services.is_empty() {
        return Err("Не нашлось ни одной сетевой службы (Wi-Fi, Ethernet).".into());
    }
    Ok(services)
}

const SERVICES_TTL: Duration = Duration::from_secs(12);
static SERVICES_CACHE: Mutex<Option<(Instant, Vec<ServiceState>)>> = Mutex::new(None);

/// Читает автонастройку и ручные прокси каждой службы.
pub fn read_services() -> Result<Vec<ServiceState>, String> {
    let cache = SERVICES_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, states)) = cache.as_ref()
        && at.elapsed() < SERVICES_TTL
    {
        return Ok(states.clone());
    }
    drop(cache);
    let states = read_services_uncached()?;
    *SERVICES_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
        Some((Instant::now(), states.clone()));
    Ok(states)
}

fn read_services_uncached() -> Result<Vec<ServiceState>, String> {
    let names = network_services()?;
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = names
            .into_iter()
            .map(|name| scope.spawn(move || read_service(&name)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err("поток чтения настроек сети завершился с ошибкой".into()))
            })
            .collect::<Vec<_>>()
    });
    results.into_iter().collect()
}

fn invalidate_services_cache() {
    *SERVICES_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn read_service(name: &str) -> Result<ServiceState, String> {
    let (auto_url, auto_enabled) =
        parse_auto_proxy(&syscmd::networksetup(&["-getautoproxyurl", name])?);
    let manual = MANUAL_KINDS
        .iter()
        .filter_map(|kind| {
            syscmd::networksetup(&[kind, name])
                .ok()
                .and_then(|out| parse_manual_proxy(&out))
        })
        .collect();
    Ok(ServiceState {
        name: name.to_owned(),
        auto_url,
        auto_enabled,
        manual,
    })
}

/// Выполняет строки shell-скрипта с правами администратора.
pub fn run_privileged(lines: &[String], prompt: &str) -> Result<(), String> {
    if lines.is_empty() {
        return Ok(());
    }
    let statement = privileged_statement(lines, prompt);
    let result = syscmd::run("/usr/bin/osascript", &["-e", &statement]);
    match result {
        Ok(run) if run.ok() => Ok(()),
        _ => Err("Настройку сети поменять не удалось — похоже, пароль администратора не был введён.".into()),
    }
}

/// Строка AppleScript, которая передаёт команды в `/bin/sh` от администратора.
fn privileged_statement(lines: &[String], prompt: &str) -> String {
    format!(
        "do shell script \"{}\" with prompt \"{}\" with administrator privileges",
        applescript_quote(&lines.join("\n")),
        applescript_quote(prompt)
    )
}

fn applescript_quote(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `'/usr/sbin/networksetup' -setautoproxyurl <служба> <адрес>` и/или `… -setautoproxystate <служба> <состояние>`.
fn networksetup_lines(service: &str, url: Option<&str>, state: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(url) = url {
        lines.push(format!(
            "'/usr/sbin/networksetup' -setautoproxyurl {} {}",
            syscmd::shell_quote(service),
            syscmd::shell_quote(url)
        ));
    }
    if let Some(state) = state {
        lines.push(format!(
            "'/usr/sbin/networksetup' -setautoproxystate {} {}",
            syscmd::shell_quote(service),
            state
        ));
    }
    lines
}

/// Что нужно сделать, чтобы поставить наш PAC на все службы.
#[derive(Debug, PartialEq, Eq)]
pub struct EnablePlan {
    /// Строки для сценария с правами администратора.
    pub lines: Vec<String>,
    /// Новое содержимое резерва `network-before.tsv`.
    pub backup: String,
}

/// План включения: для новой службы
/// в резерв попадают её прежние адрес автонастройки и состояние (`Yes`/`No`), включая чужой PAC;
/// если адрес уже равен нашему целевому PAC — пусто и `No`. Команда нужна только тем службам,
/// где наш PAC ещё не стоит или выключен.
pub fn plan_enable(services: &[ServiceState], pac: &str, backup: &str) -> EnablePlan {
    let mut backup = backup.to_owned();
    let mut known: HashSet<String> = backup
        .lines()
        .filter_map(|line| line.split('\t').next().map(str::to_owned))
        .collect();
    let mut lines = Vec::new();
    for service in services {
        if !known.contains(&service.name) {
            if service.auto_url == pac {
                backup.push_str(&format!("{}\t\tNo\n", service.name));
            } else {
                backup.push_str(&format!(
                    "{}\t{}\t{}\n",
                    service.name,
                    service.auto_url,
                    if service.auto_enabled { "Yes" } else { "No" }
                ));
            }
            known.insert(service.name.clone());
        }
        if service.auto_url != pac || !service.auto_enabled {
            lines.extend(networksetup_lines(&service.name, Some(pac), Some("on")));
        }
    }
    EnablePlan { lines, backup }
}

/// План выключения: службам, где стоит наш включённый PAC, возвращается прежняя
/// автонастройка из резерва (адрес, если он был сохранён, и состояние «выключено»,
/// если прежде она не была включена).
pub fn plan_disable(services: &[ServiceState], pac: &str, backup: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for service in services {
        if service.auto_url != pac || !service.auto_enabled {
            continue;
        }
        let saved = backup
            .lines()
            .find(|line| line.split('\t').next() == Some(service.name.as_str()))
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .unwrap_or_default();
        match saved.get(1).copied().filter(|value| !value.is_empty()) {
            Some(old_url) => {
                let was_off = saved.get(2).copied() == Some("No");
                let was_on = saved.get(2).copied() == Some("Yes");
                let state = if was_off {
                    Some("off")
                } else if was_on {
                    Some("on")
                } else {
                    None
                };
                lines.extend(networksetup_lines(&service.name, Some(old_url), state));
            }
            None => lines.extend(networksetup_lines(&service.name, None, Some("off"))),
        }
    }
    lines
}

/// Системная автонастройка по каждой службе: (везде ли наш PAC, список конфликтов).
/// Конфликт — чужой включённый автопрокси («автонастройка …») или включённый
/// веб/защищённый/SOCKS-прокси («прокси сервер:порт»).
pub fn classify(services: &[ServiceState], pac: &str) -> (bool, Vec<String>) {
    let mut pac_ok = true;
    let mut conflicts = Vec::new();
    for service in services {
        if service.auto_url == pac && service.auto_enabled {
            continue;
        }
        pac_ok = false;
        if service.auto_enabled && !service.auto_url.is_empty() {
            conflicts.push(format!("«{}»: автонастройка {}", service.name, service.auto_url));
            continue;
        }
        for (server, port) in &service.manual {
            conflicts.push(format!("«{}»: прокси {server}:{port}", service.name));
        }
    }
    (pac_ok, conflicts)
}

/// Ставит наш PAC на все сетевые службы и запоминает прежние настройки.
pub fn enable_system_proxy(port: u16) -> Result<(), String> {
    let services = read_services_uncached()?;
    let plan = plan_enable(&services, &config::pac_url(port), &read_backup());
    let backup_path = network_before_path();
    config::write_private(&backup_path, plan.backup.as_bytes(), 0o600)?;
    let result = run_privileged(&plan.lines, ENABLE_PROMPT);
    invalidate_services_cache();
    result
}

/// Возвращает службам прежнюю автонастройку из резерва (ветка «выключить» в `apply_service`).
pub fn disable_system_proxy(port: u16) -> Result<(), String> {
    let services = read_services_uncached()?;
    let lines = plan_disable(&services, &config::pac_url(port), &read_backup());
    let result = run_privileged(&lines, DISABLE_PROMPT);
    invalidate_services_cache();
    result
}

fn read_backup() -> String {
    std::fs::read_to_string(network_before_path()).unwrap_or_default()
}

/// Состояние системной автонастройки для окна.
pub fn proxy_status(port: u16) -> (bool, Vec<String>) {
    match read_services() {
        Ok(services) => classify(&services, &config::pac_url(port)),
        Err(_) => (false, Vec::new()),
    }
}

// ---------- launchd ----------

/// Команда для переменной окружения launchd: `value = None` — снять её.
#[derive(Debug, PartialEq, Eq)]
pub struct EnvCommand {
    pub name: &'static str,
    pub value: Option<String>,
}

/// Какие переменные launchd поменять: чужое значение не трогаем, своим считаем
/// только адрес текущего и прежнего порта службы.
pub fn plan_launchd_env(
    on: bool,
    port: u16,
    previous_port: Option<u16>,
    current: &HashMap<String, String>,
) -> Vec<EnvCommand> {
    let ours = config::pac_url(port).replace("/proxy.pac", "");
    let previous = previous_port.map(|port| config::pac_url(port).replace("/proxy.pac", ""));
    let value_of = |name: &str| current.get(name).map(String::as_str).unwrap_or("");
    let mut commands = Vec::new();
    let mut ours_present = false;
    let mut ours_removed = false;
    let mut foreign_present = false;
    for name in PROXY_ENV {
        let current = value_of(name);
        if on {
            let ours_before = previous.as_deref() == Some(current);
            if (current.is_empty() || ours_before) && current != ours {
                commands.push(EnvCommand {
                    name,
                    value: Some(ours.clone()),
                });
            }
            if current == ours || current.is_empty() || ours_before {
                ours_present = true;
            }
        } else if current == ours || previous.as_deref() == Some(current) {
            commands.push(EnvCommand { name, value: None });
            ours_removed = true;
        } else if !current.is_empty() {
            foreign_present = true;
        }
    }
    for name in ["NO_PROXY", "no_proxy"] {
        let current = value_of(name);
        if on {
            if current.is_empty() && ours_present {
                commands.push(EnvCommand {
                    name,
                    value: Some(NO_PROXY.to_owned()),
                });
            }
        } else if current == NO_PROXY && (ours_removed || !foreign_present) {
            commands.push(EnvCommand { name, value: None });
        }
    }
    commands
}

/// Ставит или снимает переменные прокси в окружении пользователя launchd
/// (их получают программы, запущенные потом из Dock, Finder, Spotlight).
pub fn sync_launchd_env(on: bool, port: u16, previous_port: Option<u16>) {
    let names = PROXY_ENV.into_iter().chain(["NO_PROXY", "no_proxy"]);
    let mut current = HashMap::new();
    for name in names {
        let value = syscmd::launchctl_out(&["getenv", name]).unwrap_or_default();
        current.insert(name.to_owned(), value);
    }
    for command in plan_launchd_env(on, port, previous_port, &current) {
        match command.value {
            Some(value) => {
                syscmd::launchctl(&["setenv", command.name, &value]);
            }
            None => {
                syscmd::launchctl(&["unsetenv", command.name]);
            }
        }
    }
}

/// XML-текст LaunchAgent.
pub fn agent_plist(exe: &Path, log: &Path) -> String {
    let mut dict = plist::Dictionary::new();
    dict.insert("Label".into(), plist::Value::String(AGENT_LABEL.to_owned()));
    dict.insert(
        "ProgramArguments".into(),
        plist::Value::Array(vec![
            plist::Value::String(exe.display().to_string()),
            plist::Value::String(SERVICE_ARG.to_owned()),
        ]),
    );
    dict.insert("RunAtLoad".into(), plist::Value::Boolean(true));
    dict.insert("KeepAlive".into(), plist::Value::Boolean(true));
    dict.insert(
        "ThrottleInterval".into(),
        plist::Value::Integer(10.into()),
    );
    dict.insert(
        "StandardOutPath".into(),
        plist::Value::String("/dev/null".to_owned()),
    );
    dict.insert(
        "StandardErrorPath".into(),
        plist::Value::String(log.display().to_string()),
    );
    let mut out = Vec::new();
    let _ = plist::to_writer_xml(&mut out, &dict);
    String::from_utf8_lossy(&out).into_owned()
}

/// Что сделать с LaunchAgent при применении настроек.
#[derive(Debug, PartialEq, Eq)]
enum AgentSync {
    Reinstall,
    Restart { kill: bool },
    Start,
}

fn agent_sync_action(unchanged: bool, running: bool, port_changed: bool) -> AgentSync {
    if !unchanged {
        AgentSync::Reinstall
    } else if running {
        AgentSync::Restart { kill: port_changed }
    } else {
        AgentSync::Start
    }
}

/// Записывает LaunchAgent и (пере)запускает службу релея.
pub fn install_agent(port_changed: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("не удалось определить путь программы: {err}"))?;
    let _ = std::fs::create_dir_all(logs_dir());
    let log = logs_dir().join("service.log");
    let path = agent_path();
    let text = agent_plist(&exe, &log);
    let target = agent_target();

    let unchanged = std::fs::read_to_string(&path).is_ok_and(|current| current == text);
    let running = unchanged && syscmd::launchctl_out(&["print", &target]).is_some();
    match agent_sync_action(unchanged, running, port_changed) {
        AgentSync::Reinstall => {
            syscmd::launchctl(&["bootout", &target]);
            std::thread::sleep(Duration::from_millis(300));
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            config::write_private(&path, text.as_bytes(), 0o600)?;
            syscmd::launchctl(&["enable", &target]);
            if !syscmd::launchctl(&["bootstrap", &format!("gui/{}", syscmd::uid()), &path.display().to_string()]) {
                syscmd::launchctl(&["kickstart", "-k", &target]);
            }
        }
        AgentSync::Restart { kill: true } => {
            syscmd::launchctl(&["kickstart", "-k", &target]);
        }
        AgentSync::Restart { kill: false } => {
            syscmd::launchctl(&["kickstart", &target]);
        }
        AgentSync::Start => {
            syscmd::launchctl(&["bootstrap", &format!("gui/{}", syscmd::uid()), &path.display().to_string()]);
        }
    }
    Ok(())
}

pub fn remove_agent() {
    syscmd::launchctl(&["bootout", &agent_target()]);
    let _ = std::fs::remove_file(agent_path());
}

fn agent_executable_in(path: &Path) -> Option<PathBuf> {
    let value = plist::Value::from_file(path).ok()?;
    let dictionary = value.into_dictionary()?;
    let arguments = dictionary.get("ProgramArguments")?.as_array()?;
    Some(PathBuf::from(arguments.first()?.as_string()?))
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

/// LaunchAgent релея указывает на старый путь после переноса `.app`.
pub fn agent_stale() -> bool {
    let Some(recorded) = agent_executable_in(&agent_path()) else {
        return false;
    };
    match std::env::current_exe() {
        Ok(current) => !same_path(&recorded, &current),
        Err(_) => false,
    }
}

// ---------- PAC ----------

/// Собирает текст PAC-файла: адреса всех известных программ сортируются без повторов.
pub fn pac_text(port: u16) -> String {
    let mut domains = super::apps::all_domains();
    domains.sort();
    domains.dedup();
    let list = domains.iter().map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(", ");
    format!(
        "// {app}: адреса программ из списка идут в релей, остальное — напрямую.\n// Если релей не отвечает — тоже напрямую.\nfunction FindProxyForURL(url, host) {{\n  host = host.toLowerCase();\n  var d = [{list}];\n  for (var i = 0; i < d.length; i++) {{\n    if (host == d[i] || dnsDomainIs(host, \".\" + d[i])) {{\n      return \"PROXY 127.0.0.1:{port}; DIRECT\";\n    }}\n  }}\n  return \"DIRECT\";\n}}\n",
        app = APP_DIR_NAME,
    )
}

pub fn write_pac(port: u16) -> Result<(), String> {
    let path = pac_path();
    config::write_private(&path, pac_text(port).as_bytes(), 0o644)
}

// ---------- журнал ----------

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Алгоритм Говарда Хиннанта: дни с 1970-01-01 → (год, месяц, число).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// `ГГГГ-ММ-ДД ЧЧ:ММ:СС` по местному времени (сдвиг — из `TZ`, по умолчанию не применяется).
pub fn timestamp(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let offset = local_offset_secs(now);
    let local = secs + offset;
    let days = local.div_euclid(86_400);
    let rest = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Сдвиг местного времени в секундах: спрашиваем у системы и кэшируем на минуту,
/// чтобы смена часового пояса или летнего времени не застревала до перезапуска.
fn local_offset_secs(_now: SystemTime) -> i64 {
    static OFFSET: Mutex<Option<(Instant, i64)>> = Mutex::new(None);
    let mut cache = OFFSET.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((expires, offset)) = *cache
        && Instant::now() < expires
    {
        return offset;
    }
    let offset = syscmd::run("/bin/date", &["+%z"])
        .ok()
        .and_then(|run| parse_zone_offset(&run.out()))
        .unwrap_or(0);
    *cache = Some((Instant::now() + Duration::from_secs(60), offset));
    offset
}

fn parse_zone_offset(text: &str) -> Option<i64> {
    let bytes: Vec<char> = text.trim().chars().collect();
    if bytes.len() < 5 {
        return None;
    }
    let sign = match bytes[0] {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let hours: i64 = bytes[1..3].iter().collect::<String>().parse().ok()?;
    let minutes: i64 = bytes[3..5].iter().collect::<String>().parse().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// Дописывает строку в журнал `<данные>/logs/<имя>.log`; после 2 МиБ журнал сменяется.
pub fn log_to(name: &str, message: &str) {
    log_to_in(&logs_dir(), name, message);
}

fn log_to_in(dir: &Path, name: &str, message: &str) {
    let line = format!("[{}] {message}\n", timestamp(SystemTime::now()));
    let _guard = log_guard();
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join(format!("{name}.log"));
    if std::fs::metadata(&path).map(|m| m.len() > 2 * 1024 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join(format!("{name}.old.log")));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

static LOG_LOCK: Mutex<()> = Mutex::new(());

fn log_guard() -> std::sync::MutexGuard<'static, ()> {
    LOG_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Хвост журнала `<данные>/logs/<имя>.log` (последние `max_lines` строк).
pub fn log_tail(name: &str, max_lines: usize) -> String {
    log_tail_in(&logs_dir(), name, max_lines)
}

fn log_tail_in(dir: &Path, name: &str, max_lines: usize) -> String {
    let _guard = log_guard();
    let path = dir.join(format!("{name}.log"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

/// Открывает каталог журналов в Finder.
pub fn open_logs() -> Result<(), String> {
    let dir = logs_dir();
    std::fs::create_dir_all(&dir).map_err(|err| format!("не удалось создать {}: {err}", dir.display()))?;
    let run = syscmd::run("/usr/bin/open", &[&dir.display().to_string()])?;
    if run.ok() {
        Ok(())
    } else {
        Err(format!("Не удалось открыть {}", dir.display()))
    }
}

// ---------- применение ----------

/// Это наш релей: отвечает на запрос PAC строкой `FindProxyForURL` и нашим именем,
/// чтобы не принять за свой чужой релей с таким же PAC.
pub fn is_our_relay(port: u16) -> bool {
    is_our_relay_with(
        port,
        Duration::from_millis(250),
        Duration::from_millis(500),
        Duration::from_secs(1),
    )
}

fn is_our_relay_with(port: u16, connect: Duration, io: Duration, overall: Duration) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), connect) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(io));
    let _ = stream.set_write_timeout(Some(io));
    if stream.write_all(b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").is_err() {
        return false;
    }
    let mut buf = [0u8; 4096];
    let mut text = String::new();
    // Читаем до признака нашего PAC, но не дольше overall и не больше 32 КиБ.
    let deadline = std::time::Instant::now() + overall;
    while text.len() < 32 * 1024 && std::time::Instant::now() < deadline {
        match std::io::Read::read(&mut stream, &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                text.push_str(&String::from_utf8_lossy(&buf[..n]));
                if text.contains(APP_DIR_NAME) {
                    break;
                }
            }
        }
    }
    text.contains("FindProxyForURL") && text.contains(APP_DIR_NAME)
}

/// Главный шаг после любого изменения: включить или выключить релей и системный прокси.
pub fn apply_service() -> Result<(), String> {
    let result = apply_service_inner();
    invalidate_services_cache();
    result
}

fn apply_service_inner() -> Result<(), String> {
    let mut config = config::load()?;
    if config.routed.is_empty() {
        // Переменные окружения снимаем только те, что ставили сами (порт был выбран).
        if config.service_port.is_some() {
            sync_launchd_env(false, config.port(), None);
        }
        disable_system_proxy(config.port())?;
        let _ = std::fs::remove_file(network_before_path());
        remove_agent();
        return Ok(());
    }

    let port = choose_port(config.port())?;
    let previous_port = config.service_port;
    let port_changed = config.service_port != Some(port);
    if port_changed {
        config.service_port = Some(port);
        config::save(&config)?;
    }
    write_pac(port)?;
    install_agent(port_changed)?;
    // Служба стартует не мгновенно: ждём до 5 с (50 попыток по 100 мс).
    let mut ready = false;
    for _ in 0..50 {
        if is_our_relay(port) {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !ready {
        return Err("Служба релея не запустилась. Подробности — в журнале service.log.".into());
    }
    sync_launchd_env(
        config.routed.iter().any(|id| ENV_APPS.contains(&id.as_str())),
        port,
        previous_port,
    );
    enable_system_proxy(port)
}

/// Свободный порт для релея: свой, если на нём уже слушает наш релей, иначе +1…+12.
pub fn choose_port(start: u16) -> Result<u16, String> {
    for candidate in start..=start.saturating_add(12) {
        match TcpListener::bind(("127.0.0.1", candidate)) {
            Ok(listener) => {
                drop(listener);
                return Ok(candidate);
            }
            Err(_) if is_our_relay(candidate) => return Ok(candidate),
            Err(_) => continue,
        }
    }
    Err("Не нашлось свободного порта для релея.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_follow_the_epoch() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn timestamp_has_the_log_shape() {
        let stamp = timestamp(UNIX_EPOCH);
        let shape = |c: char| c.is_ascii_digit() || c == '-' || c == ' ' || c == ':';
        assert_eq!(stamp.len(), 19, "{stamp}");
        assert!(stamp.chars().all(shape), "{stamp}");
        assert_eq!(&stamp[4..5], "-");
        assert_eq!(&stamp[10..11], " ");
    }

    #[test]
    fn zone_offset_parses() {
        assert_eq!(parse_zone_offset("+0300"), Some(10_800));
        assert_eq!(parse_zone_offset("-0530"), Some(-19_800));
        assert_eq!(parse_zone_offset("n/a"), None);
    }

    #[test]
    fn plist_escapes_and_lists_program() {
        let text = agent_plist(Path::new("/Applications/A & B.app/proxy"), Path::new("/tmp/l.log"));
        assert!(text.contains("<string>local.ai-apps-proxy.relay</string>"));
        assert!(text.contains("<string>/Applications/A &amp; B.app/proxy</string>"));
        assert!(text.contains("<string>relay-service</string>"));
    }

    #[test]
    fn agent_plist_program_path_parses() {
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-agent-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("agent.plist");
        std::fs::write(&path, agent_plist(Path::new("/tmp/ai-apps-proxy"), Path::new("/tmp/log"))).unwrap();
        assert_eq!(agent_executable_in(&path), Some(PathBuf::from("/tmp/ai-apps-proxy")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_sync_chooses_reinstall_restart_or_start() {
        assert_eq!(agent_sync_action(false, false, false), AgentSync::Reinstall);
        assert_eq!(agent_sync_action(false, true, true), AgentSync::Reinstall);
        assert_eq!(
            agent_sync_action(true, true, true),
            AgentSync::Restart { kill: true }
        );
        assert_eq!(
            agent_sync_action(true, true, false),
            AgentSync::Restart { kill: false }
        );
        assert_eq!(agent_sync_action(true, false, false), AgentSync::Start);
    }

    #[test]
    fn logs_append_rotate_and_return_the_tail() {
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(log_tail_in(&dir, "service", 10), "", "нет журнала");

        log_to_in(&dir, "service", "first");
        log_to_in(&dir, "service", "second");
        let text = log_tail_in(&dir, "service", 10);
        assert!(text.lines().count() == 2, "{text}");
        assert!(text.lines().all(|line| line.starts_with('[')), "{text}");
        assert!(text.ends_with("] second"), "{text}");
        let last = text.lines().last().unwrap().to_owned();
        assert_eq!(log_tail_in(&dir, "service", 1), last);
        assert_eq!(log_tail_in(&dir, "service", 1).matches('\n').count(), 0);

        // Файл больше 2 МиБ сменяется старым, новая строка пишется в чистый файл.
        let path = dir.join("service.log");
        std::fs::write(&path, vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
        log_to_in(&dir, "service", "after-rotation");
        assert!(dir.join("service.old.log").is_file());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.ends_with("] after-rotation\n"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_our_relay_recognizes_our_pac_and_rejects_foreign_or_closed_ports() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let server_stop = std::sync::Arc::clone(&stop);
        let server = std::thread::spawn(move || {
            while !server_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut head = [0u8; 512];
                        let _ = std::io::Read::read(&mut stream, &mut head);
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nfunction FindProxyForURL() {}\n// AIAppsProxy\n");
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        // В тесте запас по времени больше, чтобы параллельные тесты не создавали ложных таймаутов.
        let long = Duration::from_secs(5);
        assert!(is_our_relay_with(port, long, long, long));
        // Второе обращение тоже должно работать: is_our_relay не держит состояние.
        assert!(is_our_relay_with(port, long, long, long));
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let foreign_port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut head = [0u8; 512];
            let _ = std::io::Read::read(&mut stream, &mut head);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nfunction FindProxyForURL() {}\n// OtherApp\n");
        });
        assert!(!is_our_relay_with(foreign_port, long, long, long));
        server.join().unwrap();

        let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(!is_our_relay_with(closed_port, long, long, long));
    }

    #[test]
    fn choose_port_skips_a_foreign_occupied_port() {
        let blocker = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let blocked = blocker.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let Ok((mut stream, _)) = blocker.accept() else { return };
            let mut head = [0u8; 512];
            let _ = std::io::Read::read(&mut stream, &mut head);
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        });
        let chosen = choose_port(blocked).unwrap();
        assert_ne!(chosen, blocked);
        assert!((blocked + 1..=blocked.saturating_add(12)).contains(&chosen));
        server.join().unwrap();

        let free = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free_port = free.local_addr().unwrap().port();
        drop(free);
        assert_eq!(choose_port(free_port).unwrap(), free_port);
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    fn service(name: &str, auto_url: &str, auto_enabled: bool) -> ServiceState {
        ServiceState {
            name: name.into(),
            auto_url: auto_url.into(),
            auto_enabled,
            manual: Vec::new(),
        }
    }

    #[test]
    fn parses_networksetup_answers() {
        let listing = "An asterisk (*) denotes that a network service is disabled.\nWi-Fi\n*USB 10/100/1000 LAN\nThunderbolt Bridge\n";
        assert_eq!(parse_services(listing), vec!["Wi-Fi", "USB 10/100/1000 LAN", "Thunderbolt Bridge"]);
        assert_eq!(parse_auto_proxy("URL: http://127.0.0.1:8907/proxy.pac\nEnabled: Yes\n"), ("http://127.0.0.1:8907/proxy.pac".into(), true));
        assert_eq!(parse_auto_proxy("URL: (null)\nEnabled: No\n"), (String::new(), false));
        assert_eq!(
            parse_manual_proxy("Enabled: Yes\nServer: 10.0.0.2\nPort: 8080\nAuthenticated Proxy Enabled: 0\n"),
            Some(("10.0.0.2".into(), "8080".into()))
        );
        assert_eq!(parse_manual_proxy("Enabled: No\nServer: 10.0.0.2\nPort: 8080\n"), None);
    }

    #[test]
    fn enabling_sets_our_pac_and_remembers_former_state() {
        let pac = "http://127.0.0.1:8908/proxy.pac";
        let services = vec![
            service("Wi-Fi", "", false),
            service("Bob's iPhone", "http://10.0.0.1:8080/proxy.pac", true),
            service("Ethernet", "http://127.0.0.1:8907/proxy.pac", true),
        ];
        let plan = plan_enable(&services, pac, "");
        assert_eq!(
            plan.backup,
            "Wi-Fi\t\tNo\nBob's iPhone\thttp://10.0.0.1:8080/proxy.pac\tYes\nEthernet\thttp://127.0.0.1:8907/proxy.pac\tYes\n",
            "в резерв попадают и адрес, и состояние прежней автонастройки"
        );
        assert_eq!(
            plan.lines,
            vec![
                "'/usr/sbin/networksetup' -setautoproxyurl 'Wi-Fi' 'http://127.0.0.1:8908/proxy.pac'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Wi-Fi' on",
                "'/usr/sbin/networksetup' -setautoproxyurl 'Bob'\\''s iPhone' 'http://127.0.0.1:8908/proxy.pac'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Bob'\\''s iPhone' on",
                "'/usr/sbin/networksetup' -setautoproxyurl 'Ethernet' 'http://127.0.0.1:8908/proxy.pac'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Ethernet' on",
            ]
        );

        // Повторное включение: всё уже стоит — ни одной команды, резерв не меняется.
        let done: Vec<ServiceState> = services.iter().map(|s| service(&s.name, pac, true)).collect();
        let again = plan_enable(&done, pac, &plan.backup);
        assert!(again.lines.is_empty());
        assert_eq!(again.backup, plan.backup);

        // Служба, где наш PAC стоит, но выключен, — включается.
        let off = vec![service("Wi-Fi", pac, false)];
        assert_eq!(plan_enable(&off, pac, "").lines.len(), 2);
    }

    #[test]
    fn disabling_restores_what_was_before() {
        let pac = "http://127.0.0.1:8908/proxy.pac";
        let services = vec![
            service("Wi-Fi", pac, true),
            service("Ethernet", pac, true),
            service("Old", pac, true),
            service("Foreign", pac, true),
            service("VPN", "http://10.0.0.1:8080/proxy.pac", true),
        ];
        let backup = "Wi-Fi\t\tNo\nEthernet\thttp://127.0.0.1:8907/proxy.pac\tYes\nOld\thttp://x/y\tNo\nForeign\thttp://10.0.0.1:8080/proxy.pac\tYes\n";
        assert_eq!(
            plan_disable(&services, pac, backup),
            vec![
                // Прежде автопрокси не было — просто выключить.
                "'/usr/sbin/networksetup' -setautoproxystate 'Wi-Fi' off",
                // Прежде стоял наш адрес на другом порту и был включён — вернуть адрес.
                "'/usr/sbin/networksetup' -setautoproxyurl 'Ethernet' 'http://127.0.0.1:8907/proxy.pac'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Ethernet' on",
                // Адрес был, но выключен — вернуть адрес и выключить.
                "'/usr/sbin/networksetup' -setautoproxyurl 'Old' 'http://x/y'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Old' off",
                // Чужой PAC, стоявший до нас, возвращается вместе с состоянием.
                "'/usr/sbin/networksetup' -setautoproxyurl 'Foreign' 'http://10.0.0.1:8080/proxy.pac'",
                "'/usr/sbin/networksetup' -setautoproxystate 'Foreign' on",
            ],
            "чужой автопрокси (VPN) не трогается"
        );
        assert!(plan_disable(&services, pac, "").len() == 4, "без резерва — только выключить");
    }

    #[test]
    fn status_reports_conflicts() {
        let pac = "http://127.0.0.1:8908/proxy.pac";
        let clean = vec![service("Wi-Fi", pac, true), service("Ethernet", pac, true)];
        assert_eq!(classify(&clean, pac), (true, vec![]));

        let vpn = vec![service("Wi-Fi", "http://10.0.0.1:8080/proxy.pac", true)];
        assert_eq!(
            classify(&vpn, pac),
            (false, vec!["«Wi-Fi»: автонастройка http://10.0.0.1:8080/proxy.pac".to_owned()])
        );

        let mut manual = service("Wi-Fi", "", false);
        manual.manual = vec![("10.0.0.2".into(), "8080".into()), ("10.0.0.2".into(), "1080".into())];
        assert_eq!(
            classify(&[manual], pac),
            (
                false,
                vec!["«Wi-Fi»: прокси 10.0.0.2:8080".to_owned(), "«Wi-Fi»: прокси 10.0.0.2:1080".to_owned()],
            )
        );

        // Наш адрес, но выключен — не конфликт, просто «не везде наш PAC».
        assert_eq!(classify(&[service("Wi-Fi", pac, false)], pac), (false, vec![]));
    }

    #[test]
    fn applescript_quotes_backslash_and_quote() {
        assert_eq!(applescript_quote("a\"b\\c"), "a\\\"b\\\\c");
    }

    #[test]
    fn privileged_statement_quotes_service_and_prompt() {
        let lines = networksetup_lines(
            "Bob's \"Mac\"",
            Some("http://127.0.0.1:8907/proxy.pac"),
            None,
        );
        let statement = privileged_statement(&lines, "Пароль \"админа\"");
        assert_eq!(
            statement,
            r#"do shell script "'/usr/sbin/networksetup' -setautoproxyurl 'Bob'\\''s \"Mac\"' 'http://127.0.0.1:8907/proxy.pac'" with prompt "Пароль \"админа\"" with administrator privileges"#
        );
    }

    #[test]
    fn launchd_env_keeps_foreign_values_and_own_no_proxy() {
        let mut current = HashMap::new();
        current.insert("HTTPS_PROXY".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("HTTP_PROXY".to_owned(), "http://127.0.0.1:8907".to_owned());
        current.insert("https_proxy".to_owned(), String::new());
        current.insert("http_proxy".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("NO_PROXY".to_owned(), "localhost,.corp.local".to_owned());
        let commands = plan_launchd_env(true, 8908, Some(8907), &current);
        assert_eq!(
            commands,
            vec![
                EnvCommand {
                    name: "HTTP_PROXY",
                    value: Some("http://127.0.0.1:8908".to_owned()),
                },
                EnvCommand {
                    name: "https_proxy",
                    value: Some("http://127.0.0.1:8908".to_owned()),
                },
                EnvCommand {
                    name: "no_proxy",
                    value: Some(NO_PROXY.to_owned()),
                },
            ]
        );
    }

    #[test]
    fn launchd_env_removes_only_our_values() {
        let mut current = HashMap::new();
        current.insert("HTTPS_PROXY".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("HTTP_PROXY".to_owned(), "http://127.0.0.1:8908".to_owned());
        current.insert("https_proxy".to_owned(), "http://127.0.0.1:8907".to_owned());
        current.insert("NO_PROXY".to_owned(), "localhost,.corp.local".to_owned());
        current.insert("no_proxy".to_owned(), NO_PROXY.to_owned());
        let commands = plan_launchd_env(false, 8908, Some(8907), &current);
        assert_eq!(
            commands,
            vec![
                EnvCommand {
                    name: "HTTP_PROXY",
                    value: None,
                },
                EnvCommand {
                    name: "https_proxy",
                    value: None,
                },
                EnvCommand {
                    name: "no_proxy",
                    value: None,
                },
            ]
        );
    }

    #[test]
    fn launchd_env_does_not_touch_foreign_no_proxy() {
        let mut current = HashMap::new();
        current.insert("HTTPS_PROXY".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("HTTP_PROXY".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("https_proxy".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("http_proxy".to_owned(), "http://127.0.0.1:7890".to_owned());
        current.insert("NO_PROXY".to_owned(), NO_PROXY.to_owned());
        current.insert("no_proxy".to_owned(), NO_PROXY.to_owned());

        // Чужие переменные прокси и их NO_PROXY при выключении не трогаются.
        assert!(
            plan_launchd_env(false, 8908, Some(8907), &current).is_empty(),
            "при чужих PROXY_ENV наш NO_PROXY не свой"
        );

        // Если своих переменных прокси нет, NO_PROXY при включении не ставится.
        let mut without_no_proxy = current.clone();
        without_no_proxy.remove("NO_PROXY");
        without_no_proxy.remove("no_proxy");
        assert!(
            plan_launchd_env(true, 8908, Some(8907), &without_no_proxy).is_empty(),
            "при всех чужих PROXY_ENV NO_PROXY не нужен"
        );

        // Чужих прокси не осталось — наш NO_PROXY снимается при выключении.
        let mut empty = HashMap::new();
        empty.insert("NO_PROXY".to_owned(), NO_PROXY.to_owned());
        assert_eq!(
            plan_launchd_env(false, 8908, Some(8907), &empty),
            vec![EnvCommand {
                name: "NO_PROXY",
                value: None,
            }]
        );
    }
}
