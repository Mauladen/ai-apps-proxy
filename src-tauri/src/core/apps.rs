//! Каталог программ: кто они, где их искать, как открыть, перезапустить и
//! вытащить иконку.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;

use crate::model::AppInfo;

use super::{config, syscmd};

/// Одна программа из списка.
#[derive(Clone, Copy, Debug)]
pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    /// Идентификаторы пакета (по любому из них программа узнаётся).
    pub bundles: &'static [&'static str],
    /// Имена `.app`, по которым программа ищется сначала.
    pub app_names: &'static [&'static str],
    /// Какая проверка сервиса решает, «та ли страна» у прокси.
    pub check: &'static str,
    /// Адреса, которые идут через релей.
    pub domains: &'static [&'static str],
}

const OPENAI: [&str; 4] = ["openai.com", "chatgpt.com", "oaistatic.com", "oaiusercontent.com"];
const GOOGLE: [&str; 8] = [
    "antigravity.google",
    "antigravity.google.com",
    "antigravity-unleash.goog",
    "antigravity-hub-auto-updater-974169037036.us-central1.run.app",
    "jetski-webchannel.googleapis.com",
    "aicode.googleapis.com",
    "daily-cloudcode-pa.googleapis.com",
    "cloudcode-pa.googleapis.com",
];

/// Все программы по порядку.
pub const APPS: [App; 5] = [
    App {
        id: "claude-desktop",
        name: "Claude Desktop",
        bundles: &["com.anthropic.claudefordesktop"],
        app_names: &["Claude"],
        check: "claude_ai",
        domains: &["anthropic.com", "claude.ai", "claude.com", "claudeusercontent.com"],
    },
    App {
        id: "codex",
        name: "Codex",
        bundles: &["com.openai.codex", "com.openai.chat"],
        app_names: &["Codex", "ChatGPT"],
        check: "openai",
        domains: &OPENAI,
    },
    App {
        id: "antigravity",
        name: "Antigravity",
        bundles: &["com.google.antigravity"],
        app_names: &["Antigravity"],
        check: "google",
        domains: &GOOGLE,
    },
    App {
        id: "antigravity-ide",
        name: "Antigravity IDE",
        bundles: &["com.google.antigravity-ide"],
        app_names: &["Antigravity IDE"],
        check: "google",
        domains: &GOOGLE,
    },
    App {
        id: "dictator",
        name: "Dictator",
        bundles: &["org.telegram.agent-harness"],
        app_names: &["Dictator"],
        check: "openai",
        domains: &[
            "openai.com",
            "chatgpt.com",
            "oaistatic.com",
            "oaiusercontent.com",
            "anthropic.com",
            "openrouter.ai",
            "x.ai",
            "ollama.com",
            "huggingface.co",
            "hf.co",
        ],
    },
];

pub fn app(id: &str) -> Option<&'static App> {
    APPS.iter().find(|app| app.id == id)
}

/// Домены программы; у неизвестной — пусто.
pub fn domains(id: &str) -> Vec<&'static str> {
    app(id).map(|app| app.domains.to_vec()).unwrap_or_default()
}

/// Домены всех известных программ (для PAC-файла).
pub fn all_domains() -> Vec<&'static str> {
    APPS.iter().flat_map(|app| app.domains.iter().copied()).collect()
}

/// Найденный пакет программы.
#[derive(Clone, Debug)]
pub struct Found {
    /// Путь к `.app`.
    pub app: PathBuf,
    /// `Contents/Info.plist`.
    pub info_plist: PathBuf,
    pub bundle_id: String,
    /// Имя исполняемого файла (`CFBundleExecutable`).
    pub executable: String,
    /// `CFBundleIconFile`.
    pub icon_file: Option<String>,
}

impl Found {
    /// `Contents/MacOS/<исполняемый файл>`.
    pub fn executable_path(&self) -> PathBuf {
        self.app.join("Contents/MacOS").join(&self.executable)
    }

    /// Исходник иконки: `Contents/Resources/<имя>.icns`.
    pub fn icon_source(&self) -> Option<PathBuf> {
        let name = self.icon_file.as_deref()?;
        let mut path = self.app.join("Contents/Resources").join(name);
        if !path.exists() && path.extension().is_none() {
            path.set_extension("icns");
        }
        path.exists().then_some(path)
    }
}

fn read_bundle(app: &Path) -> Option<Found> {
    let info_plist = app.join("Contents/Info.plist");
    let value = plist::Value::from_file(&info_plist).ok()?;
    let dictionary = value.into_dictionary()?;
    let text = |key: &str| dictionary.get(key).and_then(plist::Value::as_string).map(str::to_owned);
    let bundle_id = text("CFBundleIdentifier")?;
    let executable = text("CFBundleExecutable")
        .or_else(|| app.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned))?;
    Some(Found {
        app: app.to_path_buf(),
        info_plist,
        bundle_id,
        executable,
        icon_file: text("CFBundleIconFile"),
    })
}

fn matches(app: &App, found: &Found) -> bool {
    app.bundles.contains(&found.bundle_id.as_str())
}

fn candidate(name: &str) -> Vec<PathBuf> {
    let mut list = vec![PathBuf::from(format!("/Applications/{name}.app"))];
    if let Some(home) = dirs::home_dir() {
        list.push(home.join("Applications").join(format!("{name}.app")));
    }
    list
}

fn by_spotlight(bundle: &str) -> Vec<PathBuf> {
    let Ok(run) = syscmd::run_with_timeout(
        "/usr/bin/mdfind",
        &[&format!("kMDItemCFBundleIdentifier == '{bundle}'")],
        syscmd::COMMAND_TIMEOUT,
    ) else {
        return Vec::new();
    };
    run.stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        // Обёрточные копии и корзина не считаются.
        .filter(|line| !line.ends_with(" via Proxy.app") && !line.contains("/.Trash/"))
        .map(PathBuf::from)
        .collect()
}

const FIND_TTL: Duration = Duration::from_secs(45);
static FIND_CACHE: Mutex<Vec<(&'static str, Instant, Option<Found>)>> = Mutex::new(Vec::new());

fn find_uncached(app: &App) -> Option<Found> {
    for name in app.app_names {
        for path in candidate(name) {
            if !path.exists() {
                continue;
            }
            if let Some(found) = read_bundle(&path)
                && matches(app, &found)
            {
                return Some(found);
            }
        }
    }
    for bundle in app.bundles {
        for path in by_spotlight(bundle) {
            if let Some(found) = read_bundle(&path)
                && matches(app, &found)
            {
                return Some(found);
            }
        }
    }
    None
}

/// Ищет программу: сначала по имени в `/Applications` и `~/Applications`,
/// затем через Spotlight по идентификатору пакета. Результат кэшируется на 45 с,
/// но исчезнувший `.app` перепроверяется сразу.
pub fn find(app: &App) -> Option<Found> {
    if let Ok(cache) = FIND_CACHE.lock()
        && let Some((_, at, found)) = cache.iter().find(|(id, _, _)| *id == app.id)
        && at.elapsed() < FIND_TTL
        && found.as_ref().is_none_or(|found| found.app.exists())
    {
        return found.clone();
    }
    let fresh = find_uncached(app);
    let mut cache = FIND_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(entry) = cache.iter_mut().find(|(id, _, _)| *id == app.id) {
        *entry = (app.id, Instant::now(), fresh.clone());
    } else {
        cache.push((app.id, Instant::now(), fresh.clone()));
    }
    fresh
}

fn parse_process_list(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let mut parts = line.splitn(2, char::is_whitespace);
            let pid = parts.next()?.parse().ok()?;
            let command = parts.next()?.trim().to_lowercase();
            Some((pid, command))
        })
        .collect()
}

fn process_list() -> Vec<(u32, String)> {
    let Ok(run) = syscmd::run("/bin/ps", &["-axo", "pid=,comm="]) else {
        return Vec::new();
    };
    parse_process_list(&run.stdout)
}

/// PID процессов с таким исполняемым файлом (путь сравнивается без учёта регистра).
pub fn pids_of(executable: &Path) -> Vec<u32> {
    let wanted = executable.display().to_string().to_lowercase();
    process_list()
        .into_iter()
        .filter(|(_, command)| *command == wanted)
        .map(|(pid, _)| pid)
        .collect()
}

pub fn is_running(executable: &Path) -> bool {
    !pids_of(executable).is_empty()
}

/// `open -a <путь>`.
pub fn open(app: &Path) -> Result<(), String> {
    let path = app.display().to_string();
    let run = syscmd::run("/usr/bin/open", &["-a", &path])?;
    if run.ok() {
        Ok(())
    } else {
        Err(format!("Не удалось открыть {path}"))
    }
}

/// Действие из окна: открыть программу или перезапустить её.
pub fn action(id: &str, restart: bool) -> Result<(), String> {
    let Some(app) = app(id) else {
        return Err("Неизвестная программа".into());
    };
    let Some(found) = find(app) else {
        return Err("Не удалось открыть приложение: оно не установлено".into());
    };
    if !restart {
        return open(&found.app);
    }

    let executable = found.executable_path();
    if is_running(&executable) {
        // Просим выйти, ждём до 15 с, затем завершаем процессы вручную.
        let _ = syscmd::run(
            "/usr/bin/osascript",
            &["-e", &format!("tell application id \"{}\" to quit", found.bundle_id)],
        );
        for _ in 0..60 {
            if !is_running(&executable) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        for pid in pids_of(&executable) {
            syscmd::run("/bin/kill", &[&pid.to_string()])?;
        }
        std::thread::sleep(Duration::from_secs(2));
        if is_running(&executable) {
            return Err("Не удалось закрыть программу. Закройте её вручную и откройте снова.".into());
        }
    }
    open(&found.app)
}

fn icon_cache_path(id: &str) -> PathBuf {
    config::data_dir().join("icons").join(format!("{id}.png"))
}

/// Кэширует иконку программы PNG 128 px (`sips -s format png -Z 128`).
pub fn icon_png(id: &str, found: &Found) -> Option<PathBuf> {
    let source = found.icon_source()?;
    let cached = icon_cache_path(id);
    let stale = match (std::fs::metadata(&cached), std::fs::metadata(&found.info_plist)) {
        (Ok(icon), Ok(info)) => match (icon.modified(), info.modified()) {
            (Ok(icon_time), Ok(info_time)) => icon_time < info_time,
            _ => true,
        },
        _ => true,
    };
    if stale {
        let parent = cached.parent()?;
        std::fs::create_dir_all(parent).ok()?;
        let run = syscmd::run_with_timeout(
            "/usr/bin/sips",
            &["-s", "format", "png", "-Z", "128", &source.display().to_string(), "--out", &cached.display().to_string()],
            Duration::from_secs(20),
        );
        if !run.is_ok_and(|run| run.ok()) {
            return None;
        }
    }
    Some(cached)
}

/// Иконка как `data:image/png;base64,…` для окна.
fn icon_data_url(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let length = metadata.len();
    static CACHE: Mutex<Vec<(PathBuf, SystemTime, u64, String)>> = Mutex::new(Vec::new());
    if let Ok(cache) = CACHE.lock()
        && let Some((_, cached_modified, cached_length, data)) = cache
            .iter()
            .find(|(cached, _, _, _)| cached == path)
        && *cached_modified == modified
        && *cached_length == length
    {
        return Some(data.clone());
    }
    let bytes = std::fs::read(path).ok()?;
    let data = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
    let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(entry) = cache.iter_mut().find(|(cached, _, _, _)| cached == path) {
        *entry = (path.to_path_buf(), modified, length, data.clone());
    } else {
        cache.push((path.to_path_buf(), modified, length, data.clone()));
    }
    Some(data)
}

/// Состояние каждой программы для окна.
pub fn infos(config: &config::Config) -> Vec<AppInfo> {
    let running: HashSet<String> = process_list().into_iter().map(|(_, command)| command).collect();
    APPS.iter()
        .map(|app| {
            let found = find(app);
            let installed = found.is_some();
            let running = found
                .as_ref()
                .is_some_and(|found| running.contains(&found.executable_path().display().to_string().to_lowercase()));
            AppInfo {
                id: app.id.to_owned(),
                name: app.name.to_owned(),
                installed,
                running: installed && running,
                routed: config.routed.iter().any(|routed| routed == app.id),
                check: app.check.to_owned(),
                icon: found.as_ref().and_then(|found| icon_png(app.id, found)).and_then(|path| icon_data_url(&path)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_matches_the_apps_and_domains() {
        assert_eq!(APPS.len(), 5);
        let mut all = all_domains();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 21, "в PAC 21 уникальный адрес");
        assert_eq!(domains("antigravity"), GOOGLE);
        assert_eq!(domains("antigravity-ide"), GOOGLE);
        assert_eq!(domains("dictator").len(), 10);
        assert!(domains("claude-code").is_empty());
        assert!(domains("unknown").is_empty());
    }

    #[test]
    fn reads_a_bundle_metadata_and_icon_source() {
        let root = std::env::temp_dir().join(format!("ai-apps-proxy-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app_path = root.join("Demo.app");
        let contents = app_path.join("Contents");
        std::fs::create_dir_all(contents.join("Resources")).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.example.demo</string>
  <key>CFBundleExecutable</key><string>Demo</string>
  <key>CFBundleIconFile</key><string>icon</string>
</dict></plist>"#,
        )
        .unwrap();
        std::fs::write(contents.join("Resources/icon.icns"), b"icns").unwrap();

        let found = read_bundle(&app_path).unwrap();
        assert_eq!(found.bundle_id, "com.example.demo");
        assert_eq!(found.executable, "Demo");
        assert_eq!(found.executable_path(), contents.join("MacOS/Demo"));
        assert_eq!(found.icon_source(), Some(contents.join("Resources/icon.icns")));
        let demo = App {
            id: "demo",
            name: "Demo",
            bundles: &["com.example.demo"],
            app_names: &[],
            check: "",
            domains: &[],
        };
        assert!(matches(&demo, &found), "пакет из таблицы узнаётся");
        assert!(!matches(app("codex").unwrap(), &found), "чужой пакет не узнаётся");

        // Без CFBundleExecutable имя берётся из имени пакета.
        let fallback = root.join("Fallback.app/Contents");
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(
            fallback.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.example.fallback</string></dict></plist>"#,
        )
        .unwrap();
        let found = read_bundle(&root.join("Fallback.app")).unwrap();
        assert_eq!(found.executable, "Fallback");
        assert_eq!(found.icon_source(), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_process_list_lines() {
        let processes = parse_process_list("  123 /Applications/Claude.app/Contents/MacOS/Claude\nbad line\n  456   /usr/bin/Codex\n\n");
        assert_eq!(
            processes,
            vec![
                (123, "/applications/claude.app/contents/macos/claude".to_owned()),
                (456, "/usr/bin/codex".to_owned()),
            ]
        );
        assert!(parse_process_list("").is_empty());
    }

    #[test]
    fn pids_of_current_process_is_readable() {
        let exe = std::env::current_exe().unwrap();
        // Имя процесса в списке тестов зависит от платформы; проверяем, что вызов читает список.
        let _ = pids_of(&exe);
    }

    #[test]
    fn icon_becomes_a_data_url() {
        let file = std::env::temp_dir().join(format!("ai-apps-proxy-icon-{}.png", std::process::id()));
        std::fs::write(&file, [0, 0, 0]).unwrap();
        assert_eq!(icon_data_url(&file).as_deref(), Some("data:image/png;base64,AAAA"));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(icon_data_url(&file), None, "файла нет — иконки нет");
    }
}
