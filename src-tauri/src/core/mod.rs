//! Логика программы без окна: настройки, релей, проверки, служба, инструменты.
//! Функции здесь вызываются из рабочих потоков; каждая возвращает текст ошибки
//! для тоста или подписи под полем (как `invoke(...)` в оригинале).

pub mod apps;
pub mod autostart;
pub mod checks;
pub mod config;
pub mod demo;
pub mod proxy;
pub mod relay;
pub mod service;
pub mod state;
pub mod syscmd;
pub mod tools;

use std::sync::{Mutex, MutexGuard};

use crate::model::{AppState, Proxy, Report};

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
    if let Some(proxy) = state.proxy.as_mut() {
        proxy.user = None;
        proxy.pass = None;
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

/// `store_proxy` (оригинал 0x100157e14): сохранить прокси; если он сменился —
/// переписать уже настроенные инструменты терминала.
fn store_proxy(found: Proxy) -> Result<(), String> {
    let mut config = config::load()?;
    let changed = config.proxy.as_ref() != Some(&found);
    config.proxy = Some(found.clone());
    config::save(&config)?;
    if changed {
        if tools::claude_code_state(Some(&found)).configured {
            tools::claude_code_enable()?;
        }
        if tools::codex_cli_state(Some(&found)).configured {
            tools::codex_cli_enable()?;
        }
        if tools::antigravity_cli_state(Some(&found)).configured {
            tools::antigravity_cli_enable()?;
        }
    }
    Ok(())
}

/// `check_proxy`: связь, страна и четыре проверки сервисов.
pub fn check_proxy() -> Result<Report, String> {
    if demo::enabled() {
        return Ok(demo::report());
    }
    checks::check_proxy()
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
