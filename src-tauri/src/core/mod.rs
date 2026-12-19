//! Логика программы без окна: настройки, релей, проверки, служба, инструменты.
//! Функции здесь вызываются из рабочих потоков; каждая возвращает текст ошибки
//! для тоста или подписи под полем (как `invoke(...)` в оригинале).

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

use std::sync::{Mutex, MutexGuard};

use crate::model::{AppState, Link, Proxy, ProxyDraft, ProxyProfile, Report};

/// Изменения настроек и системы выполняются по очереди, не вперемешку.
static CHANGES: Mutex<()> = Mutex::new(());

/// Блокирует на время изменения.
fn serial() -> MutexGuard<'static, ()> {
    CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Окно читает состояние каждые 4 с (`get_state`).
pub fn get_state() -> AppState {
    if demo::enabled() {
        return demo::state();
    }
    state::collect()
}

/// Текст для кнопки «Скопировать диагностику»: состояние без пароля, отчёт и хвост service.log.
pub fn diagnostics_text(report: Option<&Report>) -> String {
    let mut state = get_state();
    fn scrub(proxy: &mut Proxy) {
        proxy.user = None;
        proxy.pass = None;
    }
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
    let log = service::log_tail("service", 100);
    format!(
        "AIAppsProxy diagnostics\n\nstate:\n{state_json}\n\nreport:\n{report_json}\n\nservice.log (tail):\n{log}\n"
    )
}

/// `adopt_legacy` (оригинал 0x100164de8): взять прокси из настроек прежней установки.
pub fn adopt_legacy() -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    let config = config::load()?;
    if config.proxy.is_some() {
        return Ok(());
    }
    match proxy::legacy_lookup() {
        Some(found) => store_proxy(found),
        None => Err("Прежних настроек не нашлось".into()),
    }
}

/// `save_proxy(raw)` (оригинал 0x1001577a0): разобрать строку и сохранить прокси.
pub fn save_proxy(raw: &str) -> Result<(), String> {
    let found = proxy::parse(raw)?;
    // Разбор остаётся и в демо: окно показывает ошибки строки. Дальше демо ничего не меняет.
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    store_proxy(found)
}

/// Переписывает настройки уже включённых инструментов терминала на новый прокси.
fn enable_tools_for(found: &Proxy) -> Result<(), String> {
    if tools::claude_code_state(Some(found)).configured {
        tools::claude_code_enable()?;
    }
    if tools::codex_cli_state(Some(found)).configured {
        tools::codex_cli_enable()?;
    }
    if tools::antigravity_cli_state(Some(found)).configured {
        tools::antigravity_cli_enable()?;
    }
    Ok(())
}

fn save_after_proxy_change(previous: Option<Proxy>, config: &config::Config) -> Result<(), String> {
    config::save(config)?;
    if previous != config.proxy && let Some(found) = config.proxy.as_ref() {
        enable_tools_for(found)?;
    }
    Ok(())
}

/// `store_proxy` (оригинал 0x100157e14): сохранить прокси; если он сменился —
/// переписать уже настроенные инструменты терминала.
fn store_proxy(found: Proxy) -> Result<(), String> {
    let mut config = config::load()?;
    let previous = config.proxy.clone();
    let mut found = found;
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
    save_after_proxy_change(previous, &config)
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
    let mut config = config::load()?;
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
    save_after_proxy_change(previous, &config)?;
    Ok(id)
}

/// `select_profile`: выбрать активный профиль.
pub fn select_profile(id: &str) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    let mut config = config::load()?;
    if !config.profiles.iter().any(|profile| profile.id == id) {
        return Err("Профиль не найден".into());
    }
    let previous = config.proxy.clone();
    config.active_profile_id = Some(id.to_owned());
    config.ensure_profiles();
    save_after_proxy_change(previous, &config)
}

/// `delete_profile`: удалить профиль; активным становится первый оставшийся.
pub fn delete_profile(id: &str) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    let mut config = config::load()?;
    let previous = config.proxy.clone();
    let before = config.profiles.len();
    config.profiles.retain(|profile| profile.id != id);
    if config.profiles.len() == before {
        return Err("Профиль не найден".into());
    }
    if config.active_profile_id.as_deref() == Some(id) {
        config.active_profile_id = config.profiles.first().map(|profile| profile.id.clone());
    }
    config.ensure_profiles();
    save_after_proxy_change(previous, &config)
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

/// `set_routed(id, on)` (оригинал 0x1001649f4).
pub fn set_routed(id: &str, on: bool) -> Result<(), String> {
    if demo::enabled() {
        return Ok(());
    }
    let _guard = serial();
    let mut config = config::load()?;
    let previous = config.clone();
    if on && config.proxy.is_none() {
        return Err("Сначала вставьте и сохраните прокси.".into());
    }
    config.routed.retain(|routed| routed != id);
    if on {
        config.routed.push(id.to_owned());
    }
    commit_config(&previous, &config)
}

/// Сохраняет новый config и применяет его; при ошибке возвращает прежний config
/// и повторно применяет прежнее состояние системы.
fn commit_config(previous: &config::Config, next: &config::Config) -> Result<(), String> {
    config::save(next)?;
    if let Err(err) = service::apply_service() {
        let attempted = config::load().unwrap_or_else(|_| next.clone());
        let _ = config::save(previous);
        if previous.routed.is_empty() {
            // Откат включения: снимаем всё, что могла успеть поднять упавшая попытка.
            service::sync_launchd_env(false, attempted.port(), None);
            let _ = service::disable_system_proxy(attempted.port());
            let _ = std::fs::remove_file(service::network_before_path());
            service::remove_agent();
        } else {
            // Откат выключения: возвращаем прежнее работающее состояние.
            let _ = service::apply_service();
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
}
