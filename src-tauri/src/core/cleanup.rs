//! Полная очистка следов приложения: команда `cleanup` и cask при `brew uninstall --zap`.
//!
//! Помимо файлов приложения снимает системную автонастройку прокси (возвращая
//! прежнюю из `network-before.tsv`), переменные launchd и настройки инструментов
//! терминала — всё, что менялось при включении маршрутов, обёрток и службы.

use std::path::{Path, PathBuf};

use super::{autostart, config, service, syscmd, tools};

/// Убирает системные настройки и файлы приложения.
///
/// Если не удалось вернуть системную автонастройку прокси (например, отменён
/// пароль администратора), файлы не трогаются: так очистку можно повторить,
/// а `network-before.tsv` останется на месте.
pub fn run() -> Result<(), String> {
    let config = config::load().unwrap_or_default();
    let port = config.port();
    service::disable_system_proxy(port)?;
    service::sync_launchd_env(false, port, None);
    stop_agents();
    cleanup_files_in(&config::home_dir(), &config::data_dir())
}

/// Останавливает LaunchAgent приложения и релея; файлы plist убирает `cleanup_files_in`.
fn stop_agents() {
    let uid = syscmd::uid();
    for label in [service::AGENT_LABEL, autostart::APP_AGENT_LABEL] {
        syscmd::launchctl(&["bootout", &format!("gui/{uid}/{label}")]);
    }
}

/// Убирает настройки инструментов, блоки в профилях оболочки, резервные копии,
/// LaunchAgent-файлы и каталог данных.
///
/// Повреждённый пользовательский `~/.claude/settings.json` не мешает остальной
/// очистке: ошибка печатается, сам файл остаётся как был.
pub fn cleanup_files_in(home: &Path, data_dir: &Path) -> Result<(), String> {
    if let Err(err) = tools::claude_code_disable_in(home) {
        eprintln!("AIAppsProxy: {err}");
    }
    if let Err(err) = tools::codex_cli_disable_in(home) {
        eprintln!("AIAppsProxy: {err}");
    }
    if let Err(err) = tools::antigravity_cli_disable_in(home) {
        eprintln!("AIAppsProxy: {err}");
    }

    let leftovers = [
        home.join(tools::CODEX_DIR),
        home.join(tools::CODEX_BACKUPS),
        home.join(tools::AGY_DIR),
        home.join(tools::AGY_BACKUPS),
        home.join(tools::CLAUDE_BACKUPS),
        fish_conf_path_in(home, "codex"),
        fish_conf_path_in(home, "agy"),
        agent_plist_path_in(home, autostart::APP_AGENT_LABEL),
        agent_plist_path_in(home, service::AGENT_LABEL),
        data_dir.to_path_buf(),
    ];
    let mut first_error = None;
    for path in leftovers {
        if let Err(err) = remove_path(&path)
            && first_error.is_none()
        {
            first_error = Some(err);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn fish_conf_path_in(home: &Path, binary: &str) -> PathBuf {
    home.join(".config/fish/conf.d").join(format!("ai-apps-proxy-{binary}.fish"))
}

fn agent_plist_path_in(home: &Path, label: &str) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{label}.plist"))
}

fn remove_path(path: &Path) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("не удалось удалить {}: {err}", path.display())),
    };
    let result = if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|err| format!("не удалось удалить {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Proxy;
    use serde_json::Value;

    fn temp_home(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let home = std::env::temp_dir().join(format!(
            "ai-apps-proxy-cleanup-test-{}-{index}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    fn saved() -> Proxy {
        Proxy {
            host: "h".into(),
            port: 8080,
            ..Proxy::default()
        }
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn cleanup_removes_tool_edits_backups_agents_and_data() {
        let home = temp_home("everything");
        let data_dir = home.join("Library/Application Support/AIAppsProxy");

        // Профили оболочки и настройки Claude Code, изменённые включением инструментов.
        write(&home.join(".zshrc"), "export Z=1\n");
        write(&home.join(".bash_profile"), "export B=2\n");
        std::fs::create_dir_all(home.join(".config/fish")).unwrap();
        write(
            &home.join(".claude/settings.json"),
            "{\n  \"model\": \"opus\",\n  \"env\": {\n    \"FOO\": \"bar\"\n  }\n}\n",
        );
        tools::claude_code_enable_in(&home, &saved()).unwrap();
        tools::codex_cli_enable_in(&home, &saved()).unwrap();
        tools::antigravity_cli_enable_in(&home, &saved()).unwrap();
        assert!(home.join(tools::CODEX_DIR).is_dir());
        assert!(home.join(tools::CODEX_BACKUPS).is_dir());
        assert!(home.join(tools::AGY_DIR).is_dir());
        assert!(home.join(tools::AGY_BACKUPS).is_dir());
        assert!(home.join(tools::CLAUDE_BACKUPS).is_dir());
        assert!(fish_conf_path_in(&home, "codex").is_file());
        assert!(fish_conf_path_in(&home, "agy").is_file());

        // LaunchAgent-файлы приложения и чужой агент рядом.
        let relay = agent_plist_path_in(&home, service::AGENT_LABEL);
        let app = agent_plist_path_in(&home, autostart::APP_AGENT_LABEL);
        write(&relay, "relay");
        write(&app, "app");
        let foreign = agent_plist_path_in(&home, "com.example.other");
        write(&foreign, "other");

        // Каталог данных: настройки, журнал, PAC, резерв сети.
        write(&data_dir.join("config.json"), "{}\n");
        write(&data_dir.join("logs/service.log"), "log\n");
        write(&data_dir.join("proxy.pac"), "pac\n");
        write(&data_dir.join("network-before.tsv"), "Wi-Fi\t\tNo\n");

        cleanup_files_in(&home, &data_dir).unwrap();

        assert!(!home.join(tools::CODEX_DIR).exists());
        assert!(!home.join(tools::CODEX_BACKUPS).exists());
        assert!(!home.join(tools::AGY_DIR).exists());
        assert!(!home.join(tools::AGY_BACKUPS).exists());
        assert!(!home.join(tools::CLAUDE_BACKUPS).exists());
        assert!(!fish_conf_path_in(&home, "codex").exists());
        assert!(!fish_conf_path_in(&home, "agy").exists());
        assert!(!relay.exists());
        assert!(!app.exists());
        assert!(foreign.exists(), "чужой LaunchAgent не трогаем");
        assert!(!data_dir.exists());

        let zshrc = std::fs::read_to_string(home.join(".zshrc")).unwrap();
        assert_eq!(zshrc, "export Z=1\n");
        assert!(!zshrc.contains("ai-apps-proxy"));
        let bash = std::fs::read_to_string(home.join(".bash_profile")).unwrap();
        assert_eq!(bash, "export B=2\n");

        let settings: Value =
            serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(
            settings,
            serde_json::json!({"model": "opus", "env": {"FOO": "bar"}}),
            "HTTPS_PROXY убран, остальные ключи на месте"
        );

        // Повторная очистка ничего не ломает.
        cleanup_files_in(&home, &data_dir).unwrap();
        let again: Value =
            serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(again, settings);

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn corrupted_claude_settings_do_not_block_other_cleanup() {
        let home = temp_home("broken-settings");
        let data_dir = home.join("Library/Application Support/AIAppsProxy");
        write(&home.join(".claude/settings.json"), "{broken");
        write(&home.join(tools::CODEX_DIR).join("proxy.env"), "x=1\n");
        write(&data_dir.join("config.json"), "{}\n");

        cleanup_files_in(&home, &data_dir).unwrap();

        assert_eq!(
            std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
            "{broken",
            "повреждённый пользовательский файл остаётся нетронутым"
        );
        assert!(!home.join(tools::CODEX_DIR).exists());
        assert!(!data_dir.exists());

        let _ = std::fs::remove_dir_all(&home);
    }
}
