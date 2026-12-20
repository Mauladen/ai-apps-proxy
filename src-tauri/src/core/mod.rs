//! Логика программы без окна: настройки, релей, проверки, служба, инструменты.
//! Функции вызываются из рабочих потоков и возвращают текст ошибки для тоста
//! или подписи под полем.

pub mod apps;
pub mod autostart;
pub mod checks;
pub mod cleanup;
pub mod config;
pub mod demo;
pub mod proxy;
pub mod relay;
pub mod service;
pub mod state;
pub mod syscmd;
pub mod tools;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use crate::model::{AppState, Link, Proxy, ProxyDraft, ProxyProfile, Report};

/// Изменения настроек и системы выполняются по очереди, не вперемешку.
static CHANGES: Mutex<()> = Mutex::new(());

/// Блокирует на время изменения.
fn serial() -> MutexGuard<'static, ()> {
    CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Окно читает состояние каждые 4 с (`get_state`).
/// Пароли вычищаются здесь, поэтому их не видят ни окно, ни CLI `state`, ни диагностика.
pub fn get_state() -> AppState {
    let mut state = if demo::enabled() {
        demo::state()
    } else {
        state::collect()
    };
    state.hide_passwords();
    state
}

/// Текст для кнопки «Скопировать диагностику»: состояние без логина и пароля, отчёт и хвост service.log.
pub fn diagnostics_text(report: Option<&Report>) -> String {
    let state = get_state();
    let log = service::log_tail("service", 100);
    diagnostics_from(&state, report, &log)
}

fn diagnostics_from(state: &AppState, report: Option<&Report>, log: &str) -> String {
    let mut state = state.clone();
    state.hide_passwords();
    let scrub = |proxy: &mut Proxy| {
        proxy.user = None;
    };
    if let Some(proxy) = state.proxy.as_mut() {
        scrub(proxy);
    }
    for profile in state.profiles.iter_mut() {
        scrub(&mut profile.proxy);
    }
    let state_json = serde_json::to_string_pretty(&state).unwrap_or_default();
    let report_json = report
        .map(|report| serde_json::to_string_pretty(report).unwrap_or_default())
        .unwrap_or_else(|| "null".to_owned());
    format!(
        "AIAppsProxy diagnostics\n\nstate:\n{state_json}\n\nreport:\n{report_json}\n\nservice.log (tail):\n{log}\n"
    )
}

/// Взять прокси из настроек прежней установки.
pub fn adopt_legacy() -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    adopt_legacy_at(&config::config_path(), &config::home_dir(), proxy::legacy_lookup)
}

fn adopt_legacy_at(
    config_path: &Path,
    home: &Path,
    lookup: impl FnOnce() -> Option<Proxy>,
) -> Result<(), String> {
    let config = config::load_from(config_path)?;
    if config.proxy.is_some() {
        return Ok(());
    }
    match lookup() {
        Some(found) => store_proxy_at(config_path, home, found),
        None => Err("Прежних настроек не нашлось".into()),
    }
}

/// Разобрать строку и сохранить прокси.
pub fn save_proxy(raw: &str) -> Result<(), String> {
    if demo::enabled() {
        // Разбор остаётся и в демо: окно показывает ошибки строки. Дальше демо ничего не меняет.
        proxy::parse(raw)?;
        return Ok(());
    }
    let _guard = serial();
    save_proxy_at(&config::config_path(), &config::home_dir(), raw)
}

fn save_proxy_at(config_path: &Path, home: &Path, raw: &str) -> Result<(), String> {
    let found = proxy::parse(raw)?;
    store_proxy_at(config_path, home, found)
}

/// Переписывает настройки уже включённых инструментов терминала на новый прокси.
fn enable_tools_for_in(home: &Path, found: &Proxy) -> Result<(), String> {
    if tools::claude_code_state_in(home, Some(found)).configured {
        tools::claude_code_enable_in(home, found)?;
    }
    if tools::codex_cli_state_in(home, Some(found)).configured {
        tools::codex_cli_enable_in(home, found)?;
    }
    if tools::antigravity_cli_state_in(home, Some(found)).configured {
        tools::antigravity_cli_enable_in(home, found)?;
    }
    Ok(())
}

fn save_after_proxy_change_at(
    config_path: &Path,
    home: &Path,
    previous: Option<Proxy>,
    config: &config::Config,
) -> Result<(), String> {
    config::save_to(config_path, config)?;
    if previous != config.proxy && let Some(found) = config.proxy.as_ref() {
        enable_tools_for_in(home, found)?;
    }
    Ok(())
}

/// Сохранить прокси; если он сменился — переписать уже настроенные инструменты терминала.
fn store_proxy_at(config_path: &Path, home: &Path, mut found: Proxy) -> Result<(), String> {
    let mut config = config::load_from(config_path)?;
    let previous = config.proxy.clone();
    found.has_password = false;
    match config.active_profile_id.clone() {
        Some(id) if let Some(profile) = config.profiles.iter_mut().find(|profile| profile.id == id) => {
            if profile.proxy != found {
                profile.country = None;
                profile.latency_ms = None;
            }
            profile.proxy = found;
        }
        _ => {
            let id = "default".to_owned();
            config.profiles.push(ProxyProfile {
                id: id.clone(),
                proxy: found,
                country: None,
                latency_ms: None,
            });
            config.active_profile_id = Some(id);
        }
    }
    config.ensure_profiles();
    save_after_proxy_change_at(config_path, home, previous, &config)
}

fn new_profile_id(profiles: &[ProxyProfile]) -> String {
    let base = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    let mut id = format!("p-{base}");
    let mut suffix = 1;
    while profiles.iter().any(|profile| profile.id == id) {
        id = format!("p-{base}-{suffix}");
        suffix += 1;
    }
    id
}

fn existing_password(draft: &ProxyDraft, config: &config::Config) -> Option<String> {
    // Пароль берём только у того профиля, который редактируется; у нового профиля его нет.
    let id = draft.id.as_deref()?;
    config
        .profiles
        .iter()
        .find(|profile| profile.id == id)
        .and_then(|profile| profile.proxy.pass.clone())
}

/// Собирает прокси из полей формы; `existing_pass` подставляется, если пароль не меняли.
fn proxy_from_draft(draft: &ProxyDraft, existing_pass: Option<String>) -> Result<Proxy, String> {
    let host = draft.host.trim();
    if host.is_empty() {
        return Err("Укажите хост".into());
    }
    if !proxy::is_clean_host(host) {
        return Err(format!("«{host}» не похоже на адрес прокси"));
    }
    if draft.port == 0 {
        return Err("«0» не похоже на порт (нужно число 1–65535)".into());
    }
    let user = draft
        .user
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let typed_pass = draft
        .pass
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let pass = if draft.keep_password {
        typed_pass.or(existing_pass)
    } else {
        typed_pass
    };
    if user.is_none() && pass.is_some() {
        return Err("есть пароль, но нет логина".into());
    }
    Ok(Proxy {
        host: host.to_owned(),
        port: draft.port,
        protocol: draft.protocol,
        has_password: false,
        user,
        pass,
    })
}

/// `save_profile`: сохранить профиль из формы и сделать его активным.
pub fn save_profile(draft: ProxyDraft) -> Result<String, String> {
    if demo::enabled() {
        proxy_from_draft(&draft, None)?;
        return Ok(draft.id.unwrap_or_else(|| "default".into()));
    }
    let _guard = serial();
    save_profile_at(&config::config_path(), &config::home_dir(), draft)
}

fn save_profile_at(config_path: &Path, home: &Path, draft: ProxyDraft) -> Result<String, String> {
    let mut config = config::load_from(config_path)?;
    let existing_pass = existing_password(&draft, &config);
    let proxy = proxy_from_draft(&draft, existing_pass)?;
    let previous = config.proxy.clone();
    let id = match draft.id.as_deref() {
        Some(id) if let Some(profile) = config.profiles.iter_mut().find(|profile| profile.id == id) => {
            if profile.proxy != proxy {
                profile.country = None;
                profile.latency_ms = None;
            }
            profile.proxy = proxy;
            id.to_owned()
        }
        _ => {
            let id = new_profile_id(&config.profiles);
            config.profiles.push(ProxyProfile {
                id: id.clone(),
                proxy,
                country: None,
                latency_ms: None,
            });
            id
        }
    };
    config.active_profile_id = Some(id.clone());
    config.ensure_profiles();
    save_after_proxy_change_at(config_path, home, previous, &config)?;
    Ok(id)
}

/// `select_profile`: выбрать активный профиль.
pub fn select_profile(id: &str) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    select_profile_at(&config::config_path(), &config::home_dir(), id)
}

fn select_profile_at(config_path: &Path, home: &Path, id: &str) -> Result<(), String> {
    let mut config = config::load_from(config_path)?;
    if !config.profiles.iter().any(|profile| profile.id == id) {
        return Err("Профиль не найден".into());
    }
    let previous = config.proxy.clone();
    config.active_profile_id = Some(id.to_owned());
    config.ensure_profiles();
    save_after_proxy_change_at(config_path, home, previous, &config)
}

/// `delete_profile`: удалить профиль; активным становится первый оставшийся.
pub fn delete_profile(id: &str) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    delete_profile_at(&config::config_path(), &config::home_dir(), id, &RealService)
}

fn delete_profile_at(
    config_path: &Path,
    home: &Path,
    id: &str,
    ops: &dyn ServiceOps,
) -> Result<(), String> {
    let mut config = config::load_from(config_path)?;
    let previous = config.clone();
    let before = config.profiles.len();
    config.profiles.retain(|profile| profile.id != id);
    if config.profiles.len() == before {
        return Err("Профиль не найден".into());
    }
    if config.active_profile_id.as_deref() == Some(id) {
        config.active_profile_id = config.profiles.first().map(|profile| profile.id.clone());
    }
    if config.profiles.is_empty() {
        // Удалили последний профиль: не даём ensure_profiles вернуть старый proxy как новый.
        config.proxy = None;
        config.active_profile_id = None;
    } else {
        config.ensure_profiles();
    }
    if config.profiles.is_empty() && !config.routed.is_empty() {
        // Маршрут больше не через что направлять: выключаем систему и релей.
        config.routed.clear();
        commit_config_at(config_path, &previous, &config, ops)
    } else {
        save_after_proxy_change_at(config_path, home, previous.proxy, &config)
    }
}

/// `test_proxy`: проверить черновик формы, ничего не записывая в `config.json`.
pub fn test_proxy(draft: ProxyDraft) -> Result<Report, String> {
    if demo::enabled() {
        proxy_from_draft(&draft, None)?;
        return Ok(demo::report());
    }
    let config = config::load().unwrap_or_default();
    let existing_pass = existing_password(&draft, &config);
    let proxy = proxy_from_draft(&draft, existing_pass)?;
    Ok(checks::run(&proxy))
}

/// `check_proxy`: связь, страна и четыре проверки сервисов.
pub fn check_proxy() -> Result<Report, String> {
    if demo::enabled() {
        return Ok(demo::report());
    }
    let config = config::load()?;
    let Some(proxy) = config.proxy.clone() else {
        return Err("Прокси ещё не сохранён".into());
    };
    // Запоминаем, какой именно профиль проверяли: за время проверки могли выбрать другой.
    let active_id = config.active_profile_id.clone();
    let report = checks::run(&proxy);
    let _guard = serial();
    if let Ok(mut config) = config::load() {
        let mut changed = false;
        if let Some(id) = active_id
            && let Some(profile) = config.profiles.iter_mut().find(|profile| profile.id == id)
            && profile.proxy == proxy
        {
            if report.link == Link::Ok
                && !report.country.is_empty()
                && profile.country.as_deref() != Some(report.country.as_str())
            {
                profile.country = Some(report.country.clone());
                changed = true;
            }
            if report.latency_ms.is_some() && profile.latency_ms != report.latency_ms {
                profile.latency_ms = report.latency_ms;
                changed = true;
            }
        }
        if changed {
            let _ = config::save(&config);
        }
    }
    Ok(report)
}

/// Действия с системой, которые нужны `set_routed`. В тестах подменяются заглушкой.
trait ServiceOps {
    fn apply(&self) -> Result<(), String>;
    fn rollback_enable(&self, port: u16);
    fn rollback_disable(&self);
}

struct RealService;

impl ServiceOps for RealService {
    fn apply(&self) -> Result<(), String> {
        service::apply_service()
    }

    fn rollback_enable(&self, port: u16) {
        service::sync_launchd_env(false, port, None);
        let _ = service::disable_system_proxy(port);
        let _ = std::fs::remove_file(service::network_before_path());
        service::remove_agent();
    }

    fn rollback_disable(&self) {
        let _ = service::apply_service();
    }
}

/// Включить или выключить маршрут программы.
pub fn set_routed(id: &str, on: bool) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    set_routed_at(&config::config_path(), id, on, &RealService)
}

fn set_routed_at(config_path: &Path, id: &str, on: bool, ops: &dyn ServiceOps) -> Result<(), String> {
    let mut config = config::load_from(config_path)?;
    let previous = config.clone();
    if on && config.proxy.is_none() {
        return Err("Сначала вставьте и сохраните прокси.".into());
    }
    config.routed.retain(|routed| routed != id);
    if on {
        config.routed.push(id.to_owned());
    }
    commit_config_at(config_path, &previous, &config, ops)
}

/// Сохраняет новый config и применяет его; при ошибке возвращает прежний config
/// и повторно применяет прежнее состояние системы.
fn commit_config_at(
    config_path: &Path,
    previous: &config::Config,
    next: &config::Config,
    ops: &dyn ServiceOps,
) -> Result<(), String> {
    config::save_to(config_path, next)?;
    if let Err(err) = ops.apply() {
        let attempted = config::load_from(config_path).unwrap_or_else(|_| next.clone());
        let _ = config::save_to(config_path, previous);
        if previous.routed.is_empty() {
            // Откат включения: снимаем всё, что могла успеть поднять упавшая попытка.
            ops.rollback_enable(attempted.port());
        } else {
            // Откат выключения: возвращаем прежнее работающее состояние.
            ops.rollback_disable();
        }
        return Err(err);
    }
    Ok(())
}

/// Переустановить службу релея после переноса `.app`.
pub fn refresh_service() -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    service::apply_service()
}

/// `app_action(id, restart)`: открыть или перезапустить программу.
pub fn app_action(id: &str, restart: bool) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    apps::action(id, restart)
}

/// `tool_set(id, on)`.
pub fn tool_set(id: &str, on: bool) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    match id {
        tools::CLAUDE_CODE => {
            if on {
                tools::claude_code_enable()
            } else {
                tools::claude_code_disable()
            }
        }
        tools::CODEX_CLI => {
            if on {
                tools::codex_cli_enable()
            } else {
                tools::codex_cli_disable()
            }
        }
        tools::ANTIGRAVITY_CLI => {
            if on {
                tools::antigravity_cli_enable()
            } else {
                tools::antigravity_cli_disable()
            }
        }
        _ => Err("Неизвестная программа".into()),
    }
}

/// Полностью убрать системные настройки и файлы приложения (команда CLI и cask `zap`).
pub fn cleanup() -> Result<(), String> {
    cleanup::run()
}

/// Автозапуск приложения при входе в систему (`local.ai-apps-proxy.app`).
pub fn set_autostart(on: bool) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    let exe = std::env::current_exe()
        .map_err(|err| format!("не удалось определить путь приложения: {err}"))?;
    if on && exe.to_string_lossy().contains("/target/debug/") {
        eprintln!(
            "AIAppsProxy: автозапуск указывает на отладочную сборку {} — после очистки её нужно включить заново.",
            exe.display()
        );
    }
    autostart::set_autostart_in(&config::home_dir(), &exe, on)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProxyProtocol;

    fn draft(host: &str, port: u16) -> ProxyDraft {
        ProxyDraft {
            host: host.into(),
            port,
            ..ProxyDraft::default()
        }
    }

    #[test]
    fn existing_password_only_uses_the_edited_profile() {
        let mut config = config::Config::default();
        config.profiles.push(ProxyProfile {
            id: "default".into(),
            proxy: Proxy { pass: Some("secret".into()), ..Proxy::default() },
            country: None,
            latency_ms: None,
        });
        config.active_profile_id = Some("default".into());
        assert_eq!(existing_password(&ProxyDraft::default(), &config), None);
        let editing = ProxyDraft { id: Some("default".into()), ..ProxyDraft::default() };
        assert_eq!(existing_password(&editing, &config).as_deref(), Some("secret"));
    }

    #[test]
    fn proxy_from_draft_validates_and_keeps_existing_password() {
        assert_eq!(proxy_from_draft(&draft("", 8080), None).unwrap_err(), "Укажите хост");
        assert_eq!(
            proxy_from_draft(&draft("h", 0), None).unwrap_err(),
            "«0» не похоже на порт (нужно число 1–65535)"
        );
        let no_login = ProxyDraft { pass: Some("secret".into()), ..draft("h", 8080) };
        assert_eq!(proxy_from_draft(&no_login, None).unwrap_err(), "есть пароль, но нет логина");

        let keep = ProxyDraft {
            id: Some("p".into()),
            protocol: ProxyProtocol::Socks5,
            user: Some("u".into()),
            keep_password: true,
            ..draft("h", 1080)
        };
        let kept = proxy_from_draft(&keep, Some("old".into())).unwrap();
        assert_eq!(kept.protocol, ProxyProtocol::Socks5);
        assert_eq!(kept.pass.as_deref(), Some("old"));
        let cleared = proxy_from_draft(&ProxyDraft { keep_password: false, ..keep }, Some("old".into())).unwrap();
        assert_eq!(cleared.pass, None);
    }

    struct Sandbox {
        root: std::path::PathBuf,
        config: std::path::PathBuf,
        home: std::path::PathBuf,
    }

    fn sandbox(tag: &str) -> Sandbox {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ai-apps-proxy-core-{}-{index}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        Sandbox {
            config: root.join("config.json"),
            root,
            home,
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn saved(config: &Sandbox) -> config::Config {
        config::load_from(&config.config).unwrap()
    }

    #[test]
    fn save_proxy_persists_the_default_profile_and_rewrites_configured_tool() {
        let test = sandbox("save-proxy");
        let settings = test.home.join(".claude/settings.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(
            &settings,
            "{\n  \"env\": {\n    \"HTTPS_PROXY\": \"http://old:1\",\n    \"FOO\": \"bar\"\n  }\n}\n",
        )
        .unwrap();

        save_proxy_at(&test.config, &test.home, "http://u:p@h.example:8080").unwrap();

        let config = saved(&test);
        let proxy = config.proxy.as_ref().unwrap();
        assert_eq!(proxy.host, "h.example");
        assert_eq!(proxy.port, 8080);
        assert_eq!(proxy.user.as_deref(), Some("u"));
        assert_eq!(proxy.pass.as_deref(), Some("p"));
        assert_eq!(config.active_profile_id.as_deref(), Some("default"));
        assert_eq!(config.profiles.len(), 1);
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(value["env"]["HTTPS_PROXY"], "http://u:p@h.example:8080");
        assert_eq!(value["env"]["FOO"], "bar");

        // Смена прокси сбрасывает кэш страны и задержки, инструмент получает новый адрес.
        let mut config = saved(&test);
        config.profiles[0].country = Some("DE".into());
        config.profiles[0].latency_ms = Some(42);
        config::save_to(&test.config, &config).unwrap();
        save_proxy_at(&test.config, &test.home, "http://h2.example:9090").unwrap();
        let config = saved(&test);
        assert_eq!(config.proxy.as_ref().unwrap().host, "h2.example");
        assert_eq!(config.proxy.as_ref().unwrap().user, None);
        assert_eq!(config.profiles[0].country, None);
        assert_eq!(config.profiles[0].latency_ms, None);
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(value["env"]["HTTPS_PROXY"], "http://h2.example:9090");

        // Ошибка разбора не трогает файл.
        let before = std::fs::read_to_string(&test.config).unwrap();
        assert_eq!(save_proxy_at(&test.config, &test.home, "bad").unwrap_err(), "ожидал от двух до четырёх частей, а получил 1");
        assert_eq!(std::fs::read_to_string(&test.config).unwrap(), before);
    }

    #[test]
    fn profiles_save_select_update_and_delete_with_their_passwords() {
        let test = sandbox("profiles");
        let first_id = save_profile_at(
            &test.config,
            &test.home,
            ProxyDraft {
                protocol: ProxyProtocol::Http,
                user: Some("u".into()),
                pass: Some("secret".into()),
                ..draft("first.example", 8080)
            },
        )
        .unwrap();
        assert!(first_id.starts_with("p-"));
        assert_eq!(saved(&test).active_profile_id.as_deref(), Some(first_id.as_str()));

        // Редактирование без нового пароля сохраняет прежний и сбрасывает кэш при смене адреса.
        let mut config = saved(&test);
        config.profiles[0].country = Some("US".into());
        config.profiles[0].latency_ms = Some(10);
        config::save_to(&test.config, &config).unwrap();
        save_profile_at(
            &test.config,
            &test.home,
            ProxyDraft {
                id: Some(first_id.clone()),
                protocol: ProxyProtocol::Socks5,
                user: Some("u".into()),
                keep_password: true,
                ..draft("moved.example", 1080)
            },
        )
        .unwrap();
        let config = saved(&test);
        assert_eq!(config.proxy.as_ref().unwrap().host, "moved.example");
        assert_eq!(config.proxy.as_ref().unwrap().pass.as_deref(), Some("secret"));
        assert_eq!(config.profiles[0].country, None);
        assert_eq!(config.profiles[0].latency_ms, None);

        let second_id = save_profile_at(
            &test.config,
            &test.home,
            draft("second.example", 3128),
        )
        .unwrap();
        assert_ne!(first_id, second_id);
        assert_eq!(saved(&test).active_profile_id.as_deref(), Some(second_id.as_str()));

        select_profile_at(&test.config, &test.home, &first_id).unwrap();
        let config = saved(&test);
        assert_eq!(config.active_profile_id.as_deref(), Some(first_id.as_str()));
        assert_eq!(config.proxy.as_ref().unwrap().host, "moved.example");
        assert_eq!(
            select_profile_at(&test.config, &test.home, "missing").unwrap_err(),
            "Профиль не найден"
        );

        let ops = FakeService::new(Ok(()));
        delete_profile_at(&test.config, &test.home, &first_id, &ops).unwrap();
        let config = saved(&test);
        assert_eq!(config.active_profile_id.as_deref(), Some(second_id.as_str()));
        assert_eq!(config.proxy.as_ref().unwrap().host, "second.example");
        assert_eq!(
            delete_profile_at(&test.config, &test.home, &first_id, &ops).unwrap_err(),
            "Профиль не найден"
        );

        // Удаление последнего профиля убирает и активный прокси, а не возвращает его как default.
        delete_profile_at(&test.config, &test.home, &second_id, &ops).unwrap();
        let config = saved(&test);
        assert!(config.profiles.is_empty());
        assert!(config.proxy.is_none());
        assert!(config.active_profile_id.is_none());
    }

    #[test]
    fn adopt_legacy_only_fills_an_empty_config_from_the_lookup() {
        let test = sandbox("legacy");
        let looked_up = std::cell::Cell::new(false);
        adopt_legacy_at(&test.config, &test.home, || {
            looked_up.set(true);
            Some(proxy::parse("u:p@legacy.example:3128").unwrap())
        })
        .unwrap();
        assert!(looked_up.get());
        let config = saved(&test);
        assert_eq!(config.proxy.as_ref().unwrap().host, "legacy.example");
        assert_eq!(config.proxy.as_ref().unwrap().pass.as_deref(), Some("p"));

        // Свой прокси уже есть: прежние настройки не смотрим и не меняем.
        looked_up.set(false);
        adopt_legacy_at(&test.config, &test.home, || {
            looked_up.set(true);
            Some(proxy::parse("other.example:8080").unwrap())
        })
        .unwrap();
        assert!(!looked_up.get());
        assert_eq!(saved(&test).proxy.as_ref().unwrap().host, "legacy.example");

        let empty = sandbox("legacy-none");
        assert_eq!(
            adopt_legacy_at(&empty.config, &empty.home, || None).unwrap_err(),
            "Прежних настроек не нашлось"
        );
        assert!(!empty.config.exists());
    }

    struct FakeService {
        apply_result: Result<(), String>,
        calls: Mutex<Vec<String>>,
    }

    impl FakeService {
        fn new(apply_result: Result<(), String>) -> Self {
            Self {
                apply_result,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl ServiceOps for FakeService {
        fn apply(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("apply".into());
            self.apply_result.clone()
        }

        fn rollback_enable(&self, port: u16) {
            self.calls.lock().unwrap().push(format!("rollback_enable:{port}"));
        }

        fn rollback_disable(&self) {
            self.calls.lock().unwrap().push("rollback_disable".into());
        }
    }

    #[test]
    fn set_routed_requires_proxy_applies_changes_and_rolls_back_on_failure() {
        let test = sandbox("routed");
        let ok = FakeService::new(Ok(()));
        assert_eq!(
            set_routed_at(&test.config, "codex", true, &ok).unwrap_err(),
            "Сначала вставьте и сохраните прокси."
        );
        assert!(ok.calls().is_empty());
        assert!(!test.config.exists());

        save_proxy_at(&test.config, &test.home, "http://h.example:8080").unwrap();
        set_routed_at(&test.config, "codex", true, &ok).unwrap();
        assert_eq!(saved(&test).routed, vec!["codex"]);
        assert_eq!(ok.calls(), vec!["apply"]);

        // Ошибка выключения возвращает прежний config и повторно применяет его.
        let failing = FakeService::new(Err("служба не поднялась".into()));
        assert_eq!(
            set_routed_at(&test.config, "codex", false, &failing).unwrap_err(),
            "служба не поднялась"
        );
        assert_eq!(saved(&test).routed, vec!["codex"]);
        assert_eq!(failing.calls(), vec!["apply", "rollback_disable"]);

        // Ошибка включения снимает следы попытки и возвращает пустые маршруты.
        let clear = sandbox("routed-empty");
        save_proxy_at(&clear.config, &clear.home, "http://h.example:8080").unwrap();
        let mut config = saved(&clear);
        config.service_port = Some(9001);
        config::save_to(&clear.config, &config).unwrap();
        let failing = FakeService::new(Err("порт занят".into()));
        assert_eq!(
            set_routed_at(&clear.config, "claude-desktop", true, &failing).unwrap_err(),
            "порт занят"
        );
        assert!(saved(&clear).routed.is_empty());
        assert_eq!(failing.calls(), vec!["apply", "rollback_enable:9001"]);
    }

    #[test]
    fn deleting_last_profile_with_active_route_clears_routing_and_applies_it() {
        let test = sandbox("delete-last-routed");
        let id = save_profile_at(&test.config, &test.home, draft("h.example", 8080)).unwrap();
        let enabling = FakeService::new(Ok(()));
        set_routed_at(&test.config, "codex", true, &enabling).unwrap();
        assert_eq!(saved(&test).routed, vec!["codex"]);

        let disabling = FakeService::new(Ok(()));
        delete_profile_at(&test.config, &test.home, &id, &disabling).unwrap();
        let config = saved(&test);
        assert!(config.profiles.is_empty());
        assert!(config.proxy.is_none());
        assert!(config.active_profile_id.is_none());
        assert!(config.routed.is_empty());
        assert_eq!(disabling.calls(), vec!["apply"]);
    }

    #[test]
    fn deleting_last_profile_keeps_everything_when_disabling_route_fails() {
        let test = sandbox("delete-last-routed-fail");
        let id = save_profile_at(&test.config, &test.home, draft("h.example", 8080)).unwrap();
        let enabling = FakeService::new(Ok(()));
        set_routed_at(&test.config, "codex", true, &enabling).unwrap();

        let failing = FakeService::new(Err("пользователь отменил ввод пароля".into()));
        assert_eq!(
            delete_profile_at(&test.config, &test.home, &id, &failing).unwrap_err(),
            "пользователь отменил ввод пароля"
        );
        let config = saved(&test);
        assert_eq!(config.profiles.len(), 1);
        assert_eq!(config.profiles[0].id, id);
        assert_eq!(config.active_profile_id.as_deref(), Some(id.as_str()));
        assert_eq!(config.proxy.as_ref().unwrap().host, "h.example");
        assert_eq!(config.routed, vec!["codex"]);
        assert_eq!(failing.calls(), vec!["apply", "rollback_disable"]);
    }

    #[test]
    fn diagnostics_text_contains_no_login_or_password() {
        let state = AppState {
            proxy: Some(Proxy {
                host: "proxy.example".into(),
                port: 8080,
                user: Some("alice".into()),
                pass: Some("secret".into()),
                ..Proxy::default()
            }),
            profiles: vec![ProxyProfile {
                id: "p1".into(),
                proxy: Proxy {
                    host: "second.example".into(),
                    port: 1080,
                    pass: Some("hidden".into()),
                    ..Proxy::default()
                },
                country: None,
                latency_ms: None,
            }],
            ..AppState::default()
        };
        let text = diagnostics_from(&state, None, "last log line");
        assert!(text.starts_with("AIAppsProxy diagnostics\n\nstate:\n"));
        assert!(!text.contains("alice"), "{text}");
        assert!(!text.contains("secret"), "{text}");
        assert!(!text.contains("hidden"), "{text}");
        assert!(text.contains("\"has_password\": true"), "{text}");
        assert!(text.contains("report:\nnull"), "{text}");
        assert!(text.ends_with("service.log (tail):\nlast log line\n"), "{text}");
    }
}
