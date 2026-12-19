//! Команды окна (имена — как у оригинала) и запуск Tauri.
//! Вся логика блокирующая (ureq, osascript, sleep), поэтому каждая команда
//! уходит в spawn_blocking: синхронная команда Tauri выполнялась бы в главном
//! потоке и замораживала окно.

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, MenuBuilder, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager as _, Wry};

use crate::core;
use crate::model::{AppState, Proxy, ProxyDraft, Report};

const TRAY_ID: &str = "ai-apps-proxy-tray";
const MENU_OPEN: &str = "tray-open";
const MENU_PROXY: &str = "tray-proxy";
const MENU_RELAY: &str = "tray-relay";
const MENU_AUTOSTART: &str = "tray-autostart";
const MENU_LOGS: &str = "tray-logs";
const MENU_QUIT: &str = "tray-quit";

/// Пункты меню статус-бара, которые обновляются вместе с состоянием.
struct TrayMenu {
    open: MenuItem<Wry>,
    proxy: MenuItem<Wry>,
    relay: MenuItem<Wry>,
    autostart: CheckMenuItem<Wry>,
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|err| err.to_string())
}

/// Пароль окну не нужен — только признак, что он сохранён.
fn redact_password(proxy: &mut Proxy) {
    proxy.has_password = proxy.pass.as_deref().is_some_and(|pass| !pass.is_empty());
    proxy.pass = None;
}

fn for_window(mut state: AppState) -> AppState {
    if let Some(proxy) = state.proxy.as_mut() {
        redact_password(proxy);
    }
    for profile in state.profiles.iter_mut() {
        redact_password(&mut profile.proxy);
    }
    state
}

#[tauri::command]
async fn get_state(app: AppHandle) -> Result<AppState, String> {
    let state = blocking(|| for_window(core::get_state())).await?;
    refresh_tray_from_state(&app, &state);
    Ok(state)
}

#[tauri::command]
async fn save_proxy(raw: String) -> Result<(), String> {
    blocking(move || core::save_proxy(&raw)).await?
}

#[tauri::command]
async fn save_profile(draft: ProxyDraft) -> Result<String, String> {
    blocking(move || core::save_profile(draft)).await?
}

#[tauri::command]
async fn select_profile(id: String) -> Result<(), String> {
    blocking(move || core::select_profile(&id)).await?
}

#[tauri::command]
async fn delete_profile(id: String) -> Result<(), String> {
    blocking(move || core::delete_profile(&id)).await?
}

#[tauri::command]
async fn test_proxy(draft: ProxyDraft) -> Result<Report, String> {
    blocking(move || core::test_proxy(draft)).await?
}

#[tauri::command]
async fn adopt_legacy() -> Result<(), String> {
    blocking(core::adopt_legacy).await?
}

#[tauri::command]
async fn check_proxy() -> Result<Report, String> {
    blocking(core::check_proxy).await?
}

#[tauri::command]
async fn set_routed(id: String, on: bool) -> Result<(), String> {
    blocking(move || core::set_routed(&id, on)).await?
}

#[tauri::command]
async fn app_action(id: String, restart: bool) -> Result<(), String> {
    blocking(move || core::app_action(&id, restart)).await?
}

#[tauri::command]
async fn tool_set(id: String, on: bool) -> Result<(), String> {
    blocking(move || core::tool_set(&id, on)).await?
}

#[tauri::command]
async fn set_autostart(app: AppHandle, on: bool) -> Result<(), String> {
    let result = match blocking(move || core::set_autostart(on)).await {
        Ok(inner) => inner,
        Err(err) => Err(err),
    };
    refresh_tray_menu(&app);
    result
}

#[tauri::command]
async fn refresh_service() -> Result<(), String> {
    blocking(core::refresh_service).await?
}

#[tauri::command]
async fn diagnostics(report: Option<Report>) -> Result<String, String> {
    blocking(move || core::diagnostics_text(report.as_ref())).await
}

/// Какой всплывающий элемент показать при запуске (`AI_APPS_PROXY_DEMO=toast|dialog`).
#[tauri::command]
fn demo_overlay() -> Option<&'static str> {
    core::demo::overlay()
}

/// `AI_APPS_PROXY_THEME=dark|light` — принудительная тема для проверки вида.
fn forced_theme() -> Option<tauri::Theme> {
    match std::env::var("AI_APPS_PROXY_THEME").as_deref() {
        Ok("dark") => Some(tauri::Theme::Dark),
        Ok("light") => Some(tauri::Theme::Light),
        _ => None,
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn toggle_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    refresh_tray_menu(app);
}

fn proxy_label(proxy: Option<&crate::model::Proxy>) -> String {
    match proxy {
        Some(proxy) => format!("Прокси: {}:{}", proxy.host, proxy.port),
        None => "Прокси: не задан".to_owned(),
    }
}

fn relay_text(active: bool, up: bool, routed: usize) -> String {
    if active && up {
        format!("Релей: работает ({routed})")
    } else if active {
        "Релей: не отвечает".to_owned()
    } else {
        "Выключен".to_owned()
    }
}

struct TrayStatus {
    proxy: String,
    relay: String,
    autostart: bool,
}

fn tray_status_from_state(state: &AppState) -> TrayStatus {
    let routed = state.apps.iter().filter(|app| app.routed).count();
    TrayStatus {
        proxy: proxy_label(state.proxy.as_ref()),
        relay: relay_text(state.service.active, state.service.up, routed),
        autostart: state.autostart,
    }
}

fn tray_status_from_config(probe_relay: bool) -> TrayStatus {
    if core::demo::enabled() {
        let state = core::demo::state();
        return tray_status_from_state(&state);
    }
    let home = core::config::home_dir();
    let config = core::config::load().unwrap_or_default();
    let proxy = proxy_label(config.proxy.as_ref());
    let routed = config.routed.len();
    let up = if probe_relay {
        core::service::port_open(config.port())
    } else {
        routed > 0
    };
    let relay = relay_text(routed > 0, up, routed);
    TrayStatus {
        proxy,
        relay,
        autostart: core::autostart::autostart_enabled_in(&home),
    }
}

fn set_tray_menu_content(app: &AppHandle, status: TrayStatus) {
    let Some(menu) = app.try_state::<TrayMenu>() else {
        return;
    };
    let visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    let _ = menu.open.set_text(if visible {
        "Скрыть AIAppsProxy"
    } else {
        "Открыть AIAppsProxy"
    });
    let _ = menu.proxy.set_text(status.proxy);
    let _ = menu.relay.set_text(status.relay);
    let _ = menu.autostart.set_checked(status.autostart);
}

fn refresh_tray_menu_sync(app: &AppHandle) {
    set_tray_menu_content(app, tray_status_from_config(true));
}

/// Обновляет меню трея в фоновом потоке: проверка порта релея и ожидание
/// `CHANGES` не должны блокировать главный UI-поток.
fn refresh_tray_menu(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || refresh_tray_menu_sync(&app));
}

fn refresh_tray_from_state(app: &AppHandle, state: &AppState) {
    set_tray_menu_content(app, tray_status_from_state(state));
}

fn on_tray_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    match id {
        MENU_OPEN => toggle_main_window(app),
        MENU_AUTOSTART => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let current = if core::demo::enabled() {
                    core::demo::state().autostart
                } else {
                    core::autostart::autostart_enabled_in(&core::config::home_dir())
                };
                if let Err(err) = core::set_autostart(!current) {
                    eprintln!("AIAppsProxy: не удалось переключить автозапуск: {err}");
                }
                refresh_tray_menu_sync(&app);
            });
        }
        MENU_LOGS => {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(err) = core::service::open_logs() {
                    eprintln!("AIAppsProxy: не удалось открыть логи: {err}");
                }
                refresh_tray_menu_sync(&app);
            });
        }
        MENU_QUIT => app.exit(0),
        _ => {}
    }
}

fn on_tray_icon_event(tray: &tauri::tray::TrayIcon, event: TrayIconEvent) {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => toggle_main_window(tray.app_handle()),
        TrayIconEvent::Click {
            button: MouseButton::Right,
            button_state: MouseButtonState::Up,
            ..
        } => refresh_tray_menu(tray.app_handle()),
        _ => {}
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<TrayMenu> {
    let status = tray_status_from_config(false);
    let open_text = if app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
    {
        "Скрыть AIAppsProxy"
    } else {
        "Открыть AIAppsProxy"
    };
    let open = MenuItem::with_id(app, MENU_OPEN, open_text, true, None::<&str>)?;
    let proxy_item = MenuItem::with_id(app, MENU_PROXY, status.proxy, false, None::<&str>)?;
    let relay_item = MenuItem::with_id(app, MENU_RELAY, status.relay, false, None::<&str>)?;
    let autostart_item = CheckMenuItem::with_id(
        app,
        MENU_AUTOSTART,
        "Запускать при входе в систему",
        true,
        status.autostart,
        None::<&str>,
    )?;
    let logs_item = MenuItem::with_id(app, MENU_LOGS, "Открыть логи", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Выйти из AIAppsProxy", true, None::<&str>)?;
    let menu = MenuBuilder::new(app)
        .item(&open)
        .separator()
        .item(&proxy_item)
        .item(&relay_item)
        .separator()
        .item(&autostart_item)
        .item(&logs_item)
        .separator()
        .item(&quit_item)
        .build()?;
    let icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?;
    TrayIconBuilder::<Wry>::with_id(TRAY_ID)
        .icon_templated(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("AIAppsProxy")
        .on_menu_event(on_tray_menu_event)
        .on_tray_icon_event(on_tray_icon_event)
        .build(app)?;
    Ok(TrayMenu {
        open,
        proxy: proxy_item,
        relay: relay_item,
        autostart: autostart_item,
    })
}

pub fn run(start_hidden: bool) {
    let app = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            if let (Some(theme), Some(window)) = (forced_theme(), app.get_webview_window("main")) {
                // В WKWebView `prefers-color-scheme` следует за NSAppearance окна.
                window.set_theme(Some(theme))?;
            }
            let tray = build_tray(app)?;
            let _ = app.manage(tray);
            if !start_hidden {
                show_main_window(app.handle());
            }
            refresh_tray_menu(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
                refresh_tray_menu(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_proxy,
            save_profile,
            select_profile,
            delete_profile,
            test_proxy,
            adopt_legacy,
            check_proxy,
            set_routed,
            app_action,
            tool_set,
            set_autostart,
            refresh_service,
            diagnostics,
            demo_overlay
        ])
        .build(tauri::generate_context!())
        .expect("не удалось запустить окно AIAppsProxy");
    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if matches!(event, tauri::RunEvent::Reopen { .. }) {
            show_main_window(app_handle);
            refresh_tray_menu(app_handle);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все виды демо-режима. Образец каждого лежит в `fixtures/demo/<вид>.json`;
    /// его читают мок фронтенда и `tsc`, поэтому он должен совпадать с тем, что отдают команды.
    const SCENARIOS: [&str; 10] = [
        "form",
        "view",
        "ok",
        "warn",
        "legacy",
        "tools",
        "toast",
        "dialog",
        "diagnostics",
        "settings",
    ];

    #[test]
    fn relay_status_distinguishes_disabled_and_not_responding() {
        assert_eq!(relay_text(false, false, 0), "Выключен");
        assert_eq!(relay_text(true, false, 2), "Релей: не отвечает");
        assert_eq!(relay_text(true, true, 2), "Релей: работает (2)");
    }

    #[test]
    fn demo_fixtures_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/demo");
        for name in SCENARIOS {
            let text = serde_json::to_string_pretty(&serde_json::json!({
                "state": core::demo::state_for(name),
                "report": core::demo::report_for(name),
                "overlay": core::demo::overlay_for(name),
            }))
            .unwrap()
                + "\n";
            let path = dir.join(format!("{name}.json"));
            if std::env::var_os("UPDATE_FIXTURES").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &text).unwrap();
            } else {
                assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{name}: UPDATE_FIXTURES=1 cargo test");
            }
        }
    }
}
