//! Автозапуск приложения при входе в систему.
//!
//! Собственный LaunchAgent `local.ai-apps-proxy.app.plist` без `KeepAlive`:
//! он запускает текущий бинарник с `--hidden` и не перезапускает его после
//! «Выйти из AIAppsProxy». Служба релея `local.ai-apps-proxy.relay` остаётся отдельной.

use std::path::{Path, PathBuf};

use super::config;

/// Метка LaunchAgent приложения.
pub const APP_AGENT_LABEL: &str = "local.ai-apps-proxy.app";

/// Путь `~/Library/LaunchAgents/local.ai-apps-proxy.app.plist`.
pub fn agent_path_in(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{APP_AGENT_LABEL}.plist"))
}

/// XML-текст LaunchAgent приложения: запускает `exe --hidden` при входе.
pub fn app_autostart_plist(exe: &Path) -> String {
    let mut dict = plist::Dictionary::new();
    dict.insert(
        "Label".into(),
        plist::Value::String(APP_AGENT_LABEL.to_owned()),
    );
    dict.insert(
        "ProgramArguments".into(),
        plist::Value::Array(vec![
            plist::Value::String(exe.display().to_string()),
            plist::Value::String("--hidden".to_owned()),
        ]),
    );
    dict.insert("RunAtLoad".into(), plist::Value::Boolean(true));
    let mut out = Vec::new();
    let _ = plist::to_writer_xml(&mut out, &dict);
    String::from_utf8_lossy(&out).into_owned()
}

/// Включён ли автозапуск: существует ли файл LaunchAgent.
pub fn autostart_enabled_in(home: &Path) -> bool {
    agent_path_in(home).is_file()
}

/// Создаёт или удаляет LaunchAgent приложения.
pub fn set_autostart_in(home: &Path, exe: &Path, on: bool) -> Result<(), String> {
    let path = agent_path_in(home);
    if on {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("не удалось создать {}: {err}", parent.display()))?;
        }
        config::write_private(&path, app_autostart_plist(exe).as_bytes(), 0o600)
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("не удалось удалить {}: {err}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let home = std::env::temp_dir().join(format!("ai-apps-proxy-autostart-test-{}-{index}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn plist_runs_hidden_at_login_without_keep_alive() {
        let exe = Path::new("/Applications/A & B.app/Contents/MacOS/ai-apps-proxy");
        let text = app_autostart_plist(exe);
        assert!(text.contains("<string>local.ai-apps-proxy.app</string>"), "{text}");
        assert!(text.contains("<key>ProgramArguments</key>"), "{text}");
        assert!(
            text.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/ai-apps-proxy</string>"),
            "{text}"
        );
        assert!(text.contains("<string>--hidden</string>"), "{text}");
        assert!(text.contains("<key>RunAtLoad</key>"), "{text}");
        assert!(text.contains("<true/>"), "{text}");
        assert!(!text.contains("KeepAlive"), "{text}");
        assert!(!text.contains("local.ai-apps-proxy.relay"), "{text}");
    }

    #[test]
    fn autostart_creates_and_removes_the_plist() {
        let home = temp_home("toggle");
        let exe = Path::new("/Applications/AIAppsProxy.app/Contents/MacOS/ai-apps-proxy");
        assert!(!autostart_enabled_in(&home));

        set_autostart_in(&home, exe, true).unwrap();
        let path = agent_path_in(&home);
        assert!(autostart_enabled_in(&home));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), app_autostart_plist(exe));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        set_autostart_in(&home, exe, false).unwrap();
        assert!(!autostart_enabled_in(&home));
        assert!(!path.exists());
        // Повторное выключение не ошибка.
        set_autostart_in(&home, exe, false).unwrap();
    }
}
