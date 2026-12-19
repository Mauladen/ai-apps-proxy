//! Образцы состояния для проверки внешнего вида окна без обращения к системе.
//! Включаются переменной `AI_APPS_PROXY_DEMO=<вид>`: form, view, ok, warn, legacy, tools, toast, dialog, diagnostics.
//! В демо-режиме окно ничего не меняет в системе.

use crate::model::{AppInfo, AppState, Check, LegacyProxy, Link, Proxy, Report, ServiceInfo, ToolInfo, Verdict};

pub fn enabled() -> bool {
    std::env::var("AI_APPS_PROXY_DEMO").is_ok()
}

fn scenario() -> String {
    std::env::var("AI_APPS_PROXY_DEMO").unwrap_or_default()
}

fn app(id: &str, name: &str, installed: bool, running: bool, routed: bool, check: &str) -> AppInfo {
    AppInfo {
        id: id.into(),
        name: name.into(),
        installed,
        running,
        routed,
        check: check.into(),
        icon: None,
    }
}

/// Какой всплывающий элемент показать вместе с первым состоянием.
pub fn overlay() -> Option<&'static str> {
    overlay_for(&scenario())
}

pub fn overlay_for(name: &str) -> Option<&'static str> {
    match name {
        "toast" => Some("toast"),
        "dialog" => Some("dialog"),
        _ => None,
    }
}

pub fn state() -> AppState {
    state_for(&scenario())
}

pub fn report() -> Report {
    report_for(&scenario())
}

pub fn state_for(name: &str) -> AppState {
    let proxy = if name == "form" || name == "legacy" {
        None
    } else {
        Some(Proxy {
            host: "proxy.example.com".into(),
            port: 8000,
            user: None,
            pass: None,
        })
    };
    let routed = name != "form" && name != "legacy";
    AppState {
        proxy,
        legacy: if name == "legacy" {
            Some(LegacyProxy {
                host: "old.example.com".into(),
                port: 3128,
            })
        } else {
            None
        },
        apps: vec![
            app("claude-desktop", "Claude Desktop", true, true, routed, "claude_ai"),
            app("codex", "Codex", true, false, routed && name == "ok", "openai"),
            app("antigravity", "Antigravity", true, true, routed && name != "view", "google"),
            app("antigravity-ide", "Antigravity IDE", false, false, false, "google"),
            app("dictator", "Dictator", false, false, false, ""),
        ],
        service: ServiceInfo {
            active: routed,
            up: name != "warn",
            port: 8907,
            pac_ok: routed,
            conflicts: if name == "warn" {
                vec!["«Wi-Fi»: автонастройка http://127.0.0.1:8080/proxy.pac".into()]
            } else {
                Vec::new()
            },
            agent_stale: name == "diagnostics",
        },
        claude_code: ToolInfo {
            configured: name == "tools",
            current: name == "tools",
            detail: (name == "diagnostics").then(|| "settings.json повреждён".to_owned()),
        },
        codex_cli: ToolInfo {
            configured: name == "tools" || name == "ok" || name == "diagnostics",
            current: name == "tools" || name == "ok",
            detail: (name == "diagnostics").then(|| "обёртка есть, но не подключена в ~/.zshrc".to_owned()),
        },
        antigravity_cli: ToolInfo {
            configured: name == "tools" || name == "diagnostics",
            current: name == "tools",
            detail: (name == "diagnostics").then(|| "~/.ai-apps-proxy-agy/bin/agy".to_owned()),
        },
        autostart: name == "ok",
    }
}

pub fn report_for(name: &str) -> Report {
    let region = |country: &str| {
        let note = |text: String| Check {
            verdict: Verdict::Region,
            code: Some("403".into()),
            note: Some(text),
        };
        Report {
            link: Link::Ok,
            link_note: String::new(),
            ip: "203.0.113.7".into(),
            country: country.to_owned(),
            anthropic: note("Через прокси до api.anthropic.com не достучаться".into()),
            claude_ai: note("claude.ai не обслуживает страну этого IP".into()),
            openai: note("OpenAI не обслуживает страну этого IP".into()),
            google: note(format!("Google не обслуживает Antigravity в стране {country}")),
        }
    };
    if name == "warn" || name == "diagnostics" {
        return region("CN");
    }
    Report {
        link: Link::Ok,
        link_note: String::new(),
        ip: "203.0.113.7".into(),
        country: "US".into(),
        anthropic: Check::ok(400),
        claude_ai: Check::ok(200),
        openai: Check::ok(200),
        google: Check::ok(400),
    }
}
