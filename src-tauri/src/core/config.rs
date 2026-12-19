//! Хранилище настроек: каталог данных и `config.json`.
//!
//! Как у оригинала: три ключа — `proxy` (объект или null), `routed` (id программ
//! с включённым маршрутом) и `service_port` (порт локального релея или null).
//! Оригинал: `config_load` 0x10015807c, `config_save` 0x100158850,
//! `data_dir` 0x1001624f8, `config_path` 0x1001637c4.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::model::Proxy;

/// Имя каталога приложения в «Application Support».
pub const APP_DIR_NAME: &str = "AIAppsProxy";

/// Порт релея по умолчанию (оригинал: `apply_service` 0x10015f030, `main` 0x10029f4b8).
pub const DEFAULT_PORT: u16 = 8907;

/// Настройки приложения.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Сохранённый прокси.
    #[serde(default)]
    pub proxy: Option<Proxy>,
    /// Программы, чьи адреса идут через релей.
    #[serde(default)]
    pub routed: Vec<String>,
    /// Порт локального релея.
    #[serde(default)]
    pub service_port: Option<u16>,
}

impl Config {
    pub fn port(&self) -> u16 {
        self.service_port.unwrap_or(DEFAULT_PORT)
    }
}

/// Домашний каталог пользователя.
pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Каталог данных приложения; создаётся при первом обращении.
pub fn data_dir() -> PathBuf {
    static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
    DATA_DIR
        .get_or_init(|| {
            let base = dirs::data_local_dir()
                .map(|dir| dir.join(APP_DIR_NAME))
                .unwrap_or_else(|| home_dir().join(APP_DIR_NAME));
            let _ = std::fs::create_dir_all(&base);
            base
        })
        .clone()
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// Адрес PAC-файла для локального релея.
pub fn pac_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/proxy.pac")
}

/// Читает настройки. Нет файла — пустые настройки; битый файл — ошибка.
pub fn load() -> Result<Config, String> {
    let path = config_path();
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(_) => return Err(damaged(&path)),
    };
    serde_json::from_slice::<Config>(&bytes).map_err(|_| damaged(&path))
}

fn damaged(path: &Path) -> String {
    format!(
        "Файл {} повреждён и не читается — поправьте его или удалите.",
        path.display()
    )
}

/// Записывает настройки «красивым» JSON с отступом в два пробела, права 0600.
pub fn save(config: &Config) -> Result<(), String> {
    let path = config_path();
    let mut text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    text.push('\n');
    write_private(&path, text.as_bytes(), 0o600)
}

/// Атомарно записывает файл с правами `mode`. Симлинк раскрывается, чтобы
/// не заменить его обычным файлом (dotfiles, подключённые через `stow`).
pub fn write_private(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    use std::io::Write as _;
    let describe = |err: &std::io::Error| format!("не удалось записать {}: {err}", path.display());
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let tmp = temp_path(&target);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(mode);
    }
    let mut file = options.open(&tmp).map_err(|e| describe(&e))?;
    if let Err(err) = restrict(&tmp, mode) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(describe(&err));
    }
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(describe(&err));
    }
    drop(file);
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(describe(&err));
    }
    Ok(())
}

static TMP_INDEX: AtomicUsize = AtomicUsize::new(0);

/// Уникальный временный файл рядом с целевым: `.<имя>.<pid>.<счётчик>.tmp`.
pub fn temp_path(path: &Path) -> PathBuf {
    let index = TMP_INDEX.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "tmp".into());
    path.with_file_name(format!(".{name}.{}.{index}.tmp", std::process::id()))
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_keeps_key_order_and_omits_empty_login() {
        let config = Config {
            proxy: Some(Proxy {
                host: "example.com".into(),
                port: 8000,
                user: None,
                pass: None,
            }),
            routed: vec!["antigravity".into()],
            service_port: Some(8907),
        };
        let text = serde_json::to_string_pretty(&config).unwrap();
        assert!(text.contains("\"proxy\": {\n    \"host\": \"example.com\",\n    \"port\": 8000\n  }"), "{text}");
        assert!(!text.contains("\"user\""), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back, config);
        assert_eq!(Config::default().port(), DEFAULT_PORT);
    }

    #[test]
    fn missing_fields_default() {
        let config: Config = serde_json::from_str("{\"proxy\": null}").unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn temp_paths_are_unique_and_mode_is_private() {
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-config-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let first = temp_path(&dir.join("config.json"));
        let second = temp_path(&dir.join("config.json"));
        assert_ne!(first, second);
        let target = dir.join("config.json");
        write_private(&target, b"{}\n", 0o600).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_private_keeps_a_symlink_and_its_target_mode() {
        let dir = std::env::temp_dir().join(format!("ai-apps-proxy-config-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
        let target = dir.join("dotfiles/zshrc");
        std::fs::write(&target, "old\n").unwrap();
        let link = dir.join(".zshrc");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
            std::os::unix::fs::symlink(&target, &link).unwrap();
            write_private(&link, b"new\n", 0o640).unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o640);
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
