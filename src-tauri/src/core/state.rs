//! Состояние для окна — ответ `get_state` (оригинал: 0x100168fa0).
//! Ничего не меняет: читает настройки и спрашивает `networksetup`.

use crate::model::{AppState, LegacyProxy, ServiceInfo};

use super::{apps, autostart, config, proxy, service, tools};

pub fn collect() -> AppState {
    let config = config::load().unwrap_or_default();
    let port = config.port();
    let (pac_ok, conflicts) = service::proxy_status(port);
    AppState {
        proxy: config.proxy.clone(),
        // Настройки прежней установки показываются, только если своего прокси нет.
        legacy: if config.proxy.is_none() {
            proxy::legacy_lookup().map(|found| LegacyProxy {
                host: found.host,
                port: found.port,
            })
        } else {
            None
        },
        apps: apps::infos(&config),
        service: ServiceInfo {
            active: !config.routed.is_empty(),
            up: service::port_open(port),
            port,
            pac_ok,
            conflicts,
            agent_stale: service::agent_stale(),
        },
        claude_code: tools::claude_code_state(config.proxy.as_ref()),
        codex_cli: tools::codex_cli_state(config.proxy.as_ref()),
        antigravity_cli: tools::antigravity_cli_state(config.proxy.as_ref()),
        autostart: autostart::autostart_enabled_in(&config::home_dir()),
        profiles: config.profiles.clone(),
        active_profile_id: config.active_profile_id.clone(),
    }
}
