//! Команды окна (имена — как у оригинала) и запуск Tauri.
//! Вся логика блокирующая (ureq, osascript, sleep), поэтому каждая команда
//! уходит в spawn_blocking: синхронная команда Tauri выполнялась бы в главном
//! потоке и замораживала окно.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, MenuBuilder, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager as _, WebviewWindow, Wry};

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

/// Защита от гонки на macOS: клик по иконке трея сначала вызывает blur окна
/// (`Focused(false)` скрывает поповер), а затем приходит `TrayIconEvent::Click`.
const BLUR_REOPEN_GUARD: Duration = Duration::from_millis(200);

/// Последнее известное положение иконки трея (в пикселях экрана).
#[derive(Default)]
struct LastTrayRect(Mutex<Option<tauri::Rect>>);

/// Момент последнего автоскрытия поповера по потере фокуса.
#[derive(Default)]
struct LastBlurHide(Mutex<Option<Instant>>);

/// Положение поповера и якорь стрелки под иконкой трея.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PopoverPlacement {
    position: tauri::PhysicalPosition<i32>,
    /// Центр иконки трея относительно левого края окна, в CSS-пикселях.
    arrow_x: f64,
}

/// Чистый расчёт позиции поповера под иконкой трея в физических пикселях.
fn popover_placement(
    tray_pos: (f64, f64),
    tray_size: (f64, f64),
    win_size: (f64, f64),
    monitor_pos: (f64, f64),
    monitor_size: (f64, f64),
    scale: f64,
) -> PopoverPlacement {
    let margin = 8.0 * scale;
    let gap = 6.0 * scale;
    let (tray_x, tray_y) = tray_pos;
    let (tray_w, tray_h) = tray_size;
    let (win_w, win_h) = win_size;
    let (monitor_x, monitor_y) = monitor_pos;
    let (monitor_w, monitor_h) = monitor_size;

    let centered = tray_x + (tray_w - win_w) / 2.0;
    let min_x = monitor_x + margin;
    let max_x = (monitor_x + monitor_w - win_w - margin).max(min_x);
    let x = centered.clamp(min_x, max_x);

    let below = tray_y + tray_h + gap;
    let max_y = monitor_y + monitor_h - win_h - margin;
    let y = below.min(max_y);

    let position = tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32);
    let arrow_x = (tray_x + tray_w / 2.0 - f64::from(position.x)) / scale;
    PopoverPlacement { position, arrow_x }
}

fn should_suppress_reopen(last_blur: Option<Instant>, now: Instant) -> bool {
    last_blur.is_some_and(|at| now.saturating_duration_since(at) < BLUR_REOPEN_GUARD)
}

/// Переводит `Rect` из события трея в физические координаты с учётом `scale`.
fn tray_rect_physical(rect: tauri::Rect, scale: f64) -> ((f64, f64), (f64, f64)) {
    let (px, py) = match rect.position {
        tauri::Position::Physical(pos) => (f64::from(pos.x), f64::from(pos.y)),
        tauri::Position::Logical(pos) => (pos.x * scale, pos.y * scale),
    };
    let (sw, sh) = match rect.size {
        tauri::Size::Physical(size) => (f64::from(size.width), f64::from(size.height)),
        tauri::Size::Logical(size) => (size.width * scale, size.height * scale),
    };
    ((px, py), (sw, sh))
}

fn remember_tray_rect(app: &AppHandle, rect: tauri::Rect) {
    if let Some(state) = app.try_state::<LastTrayRect>()
        && let Ok(mut slot) = state.0.lock()
    {
        *slot = Some(rect);
    }
}

fn monitor_for_tray_rect(app: &AppHandle, window: &WebviewWindow, rect: tauri::Rect) -> Option<tauri::Monitor> {
    if let Ok(monitors) = app.available_monitors() {
        for monitor in monitors {
            let scale = monitor.scale_factor();
            let ((tx, ty), (tw, th)) = tray_rect_physical(rect, scale);
            let cx = tx + tw / 2.0;
            let cy = ty + th / 2.0;
            let pos = monitor.position();
            let size = monitor.size();
            let mx = f64::from(pos.x);
            let my = f64::from(pos.y);
            let mw = f64::from(size.width);
            let mh = f64::from(size.height);
            if cx >= mx && cx < mx + mw && cy >= my && cy < my + mh {
                return Some(monitor);
            }
        }
    }
    window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
}

fn place_popover(app: &AppHandle, window: &WebviewWindow, rect: Option<tauri::Rect>) {
    if let Some(rect) = rect {
        remember_tray_rect(app, rect);
    }
    let rect = rect
        .or_else(|| {
            app.tray_by_id(TRAY_ID)
                .and_then(|tray| tray.rect().ok().flatten())
        })
        .or_else(|| {
            app.try_state::<LastTrayRect>()
                .and_then(|state| state.0.lock().ok().and_then(|slot| *slot))
        });
    let Some(rect) = rect else {
        return;
    };

    let Some(monitor) = monitor_for_tray_rect(app, window, rect) else {
        return;
    };
    let scale = monitor.scale_factor();
    let (tray_pos, tray_size) = tray_rect_physical(rect, scale);
    let win = window.outer_size().unwrap_or_else(|_| {
        tauri::PhysicalSize::new((390.0 * scale).round() as u32, (730.0 * scale).round() as u32)
    });
    let monitor_pos = monitor.position();
    let monitor_size = monitor.size();
    let placement = popover_placement(
        tray_pos,
        tray_size,
        (f64::from(win.width), f64::from(win.height)),
        (f64::from(monitor_pos.x), f64::from(monitor_pos.y)),
        (f64::from(monitor_size.width), f64::from(monitor_size.height)),
        scale,
    );
    let _ = window.set_position(placement.position);
    let _ = window.eval(format!(
        "document.documentElement.style.setProperty('--popover-arrow-x', '{:.1}px')",
        placement.arrow_x
    ));
}

/// Показ окна без позиционирования — только для демо-режима при старте.
fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn show_popover(app: &AppHandle, window: &WebviewWindow, rect: Option<tauri::Rect>) {
    place_popover(app, window, rect);
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

fn toggle_popover(app: &AppHandle, rect: Option<tauri::Rect>, respect_blur_guard: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        let suppressed = respect_blur_guard
            && app
                .try_state::<LastBlurHide>()
                .and_then(|state| state.0.lock().ok().and_then(|mut slot| slot.take()))
                .is_some_and(|at| should_suppress_reopen(Some(at), Instant::now()));
        if !suppressed {
            show_popover(app, &window, rect);
        }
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
        MENU_OPEN => toggle_popover(app, None, false),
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
            rect,
            ..
        } => {
            let app = tray.app_handle();
            remember_tray_rect(app, rect);
            toggle_popover(app, Some(rect), true);
        }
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
            app.manage(LastTrayRect::default());
            app.manage(LastBlurHide::default());
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            if let (Some(theme), Some(window)) = (forced_theme(), app.get_webview_window("main")) {
                // В WKWebView `prefers-color-scheme` следует за NSAppearance окна.
                window.set_theme(Some(theme))?;
            }
            let tray = build_tray(app)?;
            let _ = app.manage(tray);
            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                // Поповер должен открываться на текущем рабочем столе, а не
                // перекидывать пользователя на Space, где окно было создано.
                let _ = window.set_visible_on_all_workspaces(true);
            }
            if core::demo::enabled() && !start_hidden {
                // Приложение живёт в статус-баре; окно при старте показываем
                // только в демо-режиме для визуальной проверки.
                show_main_window(app.handle());
            }
            refresh_tray_menu(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                    refresh_tray_menu(window.app_handle());
                }
                tauri::WindowEvent::Focused(false)
                    if !core::demo::enabled() && window.is_visible().unwrap_or(false) =>
                {
                    let _ = window.hide();
                    let app = window.app_handle();
                    if let Some(state) = app.try_state::<LastBlurHide>()
                        && let Ok(mut slot) = state.0.lock()
                    {
                        *slot = Some(Instant::now());
                    }
                    refresh_tray_menu(app);
                }
                _ => {}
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
            if let Some(window) = app_handle.get_webview_window("main") {
                show_popover(app_handle, &window, None);
            }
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
    fn popover_placement_centers_under_tray_icon() {
        let placement = popover_placement(
            (700.0, 0.0),
            (24.0, 24.0),
            (390.0, 730.0),
            (0.0, 0.0),
            (1440.0, 900.0),
            1.0,
        );
        assert_eq!(placement.position, tauri::PhysicalPosition::new(517, 30));
        assert_eq!(placement.arrow_x, 195.0);
    }

    #[test]
    fn popover_placement_clamps_at_right_edge() {
        // Иконка рядом с часами macOS.
        let placement = popover_placement(
            (1400.0, 0.0),
            (24.0, 24.0),
            (390.0, 730.0),
            (0.0, 0.0),
            (1440.0, 900.0),
            1.0,
        );
        assert_eq!(placement.position.x, 1440 - 390 - 8);
        assert_eq!(placement.position.y, 30);
        assert_eq!(placement.arrow_x, 370.0);
    }

    #[test]
    fn popover_placement_clamps_at_left_and_bottom_edges() {
        let placement = popover_placement(
            (0.0, 850.0),
            (24.0, 24.0),
            (390.0, 730.0),
            (0.0, 0.0),
            (1440.0, 900.0),
            1.0,
        );
        assert_eq!(placement.position.x, 8);
        assert_eq!(placement.position.y, 900 - 730 - 8);
        assert_eq!(placement.arrow_x, 4.0);
    }

    #[test]
    fn popover_placement_on_secondary_monitor_with_retina_scale() {
        let placement = popover_placement(
            (4000.0, 40.0),
            (48.0, 48.1),
            (780.0, 1460.0),
            (2880.0, 0.0),
            (3840.0, 2160.0),
            2.0,
        );
        // Центр: 4000 + (48 - 780) / 2 = 3634 (в пределах второго монитора).
        assert_eq!(placement.position.x, 3634);
        // Низ иконки: 40 + 48 + 12 = 100.
        assert_eq!(placement.position.y, 100);
        assert_eq!(placement.arrow_x, 195.0);
    }

    #[test]
    fn blur_reopen_guard_suppresses_only_within_window() {
        let now = Instant::now();
        assert!(!should_suppress_reopen(None, now));
        assert!(should_suppress_reopen(Some(now - Duration::from_millis(50)), now));
        assert!(!should_suppress_reopen(Some(now - Duration::from_millis(250)), now));
    }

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
