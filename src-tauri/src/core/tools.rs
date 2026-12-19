//! Инструменты терминала: Claude Code, Codex CLI и Antigravity CLI.
//!
//! Claude Code получает адрес сохранённого прокси в `~/.claude/settings.json`
//! (`env.HTTPS_PROXY`). Codex CLI и Antigravity CLI запускаются через обёртку:
//! каталог с файлом настроек, сценарием-обёрткой и строкой в файлах оболочки.
//!
//! Оригинал (src/tools.rs): `tool_set` 0x100167cc0, Claude Code 0x1001593a8,
//! Codex CLI 0x100159bcc, статусы 0x100159244 и 0x100159864.
//! Обёртка Codex у оригинала живёт в `~/.codex-proxy`; здесь — в собственном
//! каталоге, чтобы не трогать файлы другой установки.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::model::{Proxy, ToolInfo};

use super::service::NO_PROXY;
use super::{config, proxy, service, syscmd};

pub const CLAUDE_CODE: &str = "claude-code";
pub const CODEX_CLI: &str = "codex-cli";
pub const ANTIGRAVITY_CLI: &str = "antigravity-cli";

/// Каталог обёртки Codex CLI (в домашнем каталоге).
pub(crate) const CODEX_DIR: &str = ".ai-apps-proxy-codex";
/// Резервные копии файлов оболочки перед правкой.
pub(crate) const CODEX_BACKUPS: &str = ".ai-apps-proxy-codex-backups";
/// Границы блока Codex CLI, который добавляется в файлы оболочки.
const CODEX_MARK_START: &str = "# >>> ai-apps-proxy codex >>>";
const CODEX_MARK_END: &str = "# <<< ai-apps-proxy codex <<<";

/// Каталог обёртки Antigravity CLI (в домашнем каталоге).
pub(crate) const AGY_DIR: &str = ".ai-apps-proxy-agy";
/// Резервные копии файлов оболочки перед правкой.
pub(crate) const AGY_BACKUPS: &str = ".ai-apps-proxy-agy-backups";
/// Резервные копии `~/.claude/settings.json` перед правкой.
pub(crate) const CLAUDE_BACKUPS: &str = ".claude/proxy-backups";
/// Границы блока Antigravity CLI, который добавляется в файлы оболочки.
const AGY_MARK_START: &str = "# >>> ai-apps-proxy agy >>>";
const AGY_MARK_END: &str = "# <<< ai-apps-proxy agy <<<";

/// Права обёртки.
const WRAPPER_MODE: u32 = 0o755;
/// Права файла с настройками обёртки: в нём логин и пароль прокси.
const ENV_MODE: u32 = 0o600;
/// Сколько последних резервных копий хранить.
const BACKUPS_KEPT: usize = 5;

/// Описание PATH-обёртки CLI-инструмента.
struct WrapperSpec {
    /// Каталог обёртки в домашнем каталоге.
    dir: &'static str,
    /// Каталог резервных копий в домашнем каталоге.
    backups: &'static str,
    /// Границы блока в файлах оболочки.
    mark_start: &'static str,
    mark_end: &'static str,
    /// Имя исполняемого файла обёртки.
    binary: &'static str,
    /// Префикс переменных в `proxy.env`: `<PREFIX>_PROXY_URL` и т. д.
    prefix: &'static str,
    /// Известные места настоящего бинарника: `~/…` или абсолютный путь.
    candidates: &'static [&'static str],
    /// Сообщение об ошибке, если бинарник не найден.
    missing: &'static str,
}

// ---------- общее ----------

fn shell_files_in(home: &Path) -> Vec<PathBuf> {
    [".zshrc", ".zprofile", ".zshenv", ".bash_profile", ".bashrc", ".profile"]
        .iter()
        .map(|name| home.join(name))
        .filter(|path| path.exists())
        .collect()
}

fn file_label(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Имя для резервной копии: `<префикс>-ГГГГММДД-ЧЧММСС`.
fn stamped(prefix: &str) -> String {
    let stamp = service::timestamp(SystemTime::now());
    let mut parts = stamp.split([' ', ':']);
    let date = parts.next().unwrap_or("").replace('-', "");
    format!("{prefix}-{date}-{}", parts.collect::<Vec<_>>().concat())
}

fn backup(file: &Path, dir: &Path, prefix: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("не удалось создать {}: {err}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let base = stamped(prefix);
    let mut dest = dir.join(&base);
    let mut suffix = 0u32;
    while dest.exists() {
        suffix += 1;
        dest = dir.join(format!("{base}-{suffix}"));
    }
    std::fs::copy(file, &dest)
        .map(|_| ())
        .map_err(|err| format!("не удалось сохранить резервную копию {}: {err}", file.display()))?;
    let prefix = format!("{prefix}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut copies: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    copies.sort();
    for old in copies.iter().rev().skip(BACKUPS_KEPT) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// Права существующего файла (с переходом по симлинку); если файла нет — `default`.
#[cfg(unix)]
fn existing_mode(path: &Path, default: u32) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o777)
        .unwrap_or(default)
}

#[cfg(not(unix))]
fn existing_mode(_path: &Path, default: u32) -> u32 {
    default
}

#[cfg(test)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|err| format!("не удалось сменить права {}: {err}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

// ---------- Claude Code ----------

fn claude_settings_path(home: &Path) -> PathBuf {
    home.join(".claude/settings.json")
}

/// Содержимое `settings.json` как объект. Нет файла — пустой объект.
fn claude_settings_in(home: &Path) -> Result<Map<String, Value>, String> {
    let path = claude_settings_path(home);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(Map::new()),
    };
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("Файл {} повреждён и не читается — поправьте его или удалите.", file_label(&path, home)))?;
    match value {
        Value::Object(settings) => Ok(settings),
        _ => Err("В ~/.claude/settings.json не объект JSON — поправьте файл вручную.".to_owned()),
    }
}

fn claude_save_in(home: &Path, settings: &Map<String, Value>) -> Result<(), String> {
    let path = claude_settings_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("не удалось записать {}: {err}", file_label(&path, home)))?;
    }
    if path.exists() {
        backup(&path, &home.join(CLAUDE_BACKUPS), "settings")?;
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(settings.clone())).map_err(|err| err.to_string())?;
    text.push('\n');
    let has_password = settings
        .get("env")
        .and_then(|env| env.get("HTTPS_PROXY"))
        .and_then(Value::as_str)
        .is_some_and(|url| url.contains('@'));
    let mode = if has_password {
        ENV_MODE
    } else {
        existing_mode(&path, 0o644)
    };
    config::write_private(&path, text.as_bytes(), mode)
}

/// Ставит `env.HTTPS_PROXY` — адрес сохранённого прокси; другие ключи не трогает.
pub fn claude_code_enable_in(home: &Path, saved: &Proxy) -> Result<(), String> {
    let mut settings = claude_settings_in(home)?;
    let entry = settings
        .entry("env")
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        return Err("В ~/.claude/settings.json не объект JSON — поправьте файл вручную.".into());
    }
    entry["HTTPS_PROXY"] = Value::String(proxy::url(saved));
    claude_save_in(home, &settings)
}

/// Убирает `env.HTTPS_PROXY`; пустой `env` тоже удаляется. Прежнее значение не возвращается.
pub fn claude_code_disable_in(home: &Path) -> Result<(), String> {
    let mut settings = claude_settings_in(home)?;
    let Some(env) = settings.get_mut("env").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    if env.remove("HTTPS_PROXY").is_none() {
        return Ok(());
    }
    if env.is_empty() {
        settings.remove("env");
    }
    claude_save_in(home, &settings)
}

pub fn claude_code_state_in(home: &Path, current_proxy: Option<&Proxy>) -> ToolInfo {
    match claude_settings_in(home) {
        Ok(settings) => {
            let value = settings
                .get("env")
                .and_then(Value::as_object)
                .and_then(|env| env.get("HTTPS_PROXY"))
                .and_then(Value::as_str);
            ToolInfo {
                configured: value.is_some(),
                current: value.is_some_and(|value| current_proxy.is_some_and(|saved| proxy::url(saved) == value)),
                detail: Some("~/.claude/settings.json".to_owned()),
            }
        }
        Err(_) => ToolInfo {
            configured: false,
            current: false,
            detail: Some("settings.json повреждён".into()),
        },
    }
}

pub fn claude_code_enable() -> Result<(), String> {
    let Some(saved) = config::load()?.proxy else {
        return Err("Сначала сохраните прокси.".into());
    };
    claude_code_enable_in(&config::home_dir(), &saved)
}

pub fn claude_code_disable() -> Result<(), String> {
    claude_code_disable_in(&config::home_dir())
}

pub fn claude_code_state(current_proxy: Option<&Proxy>) -> ToolInfo {
    claude_code_state_in(&config::home_dir(), current_proxy)
}

// ---------- PATH-обёртки ----------

const CODEX_WRAPPER: WrapperSpec = WrapperSpec {
    dir: CODEX_DIR,
    backups: CODEX_BACKUPS,
    mark_start: CODEX_MARK_START,
    mark_end: CODEX_MARK_END,
    binary: "codex",
    prefix: "CODEX",
    candidates: &[
        "~/.npm-global/bin/codex",
        "/opt/homebrew/bin/codex",
        "/usr/local/bin/codex",
        "~/.local/bin/codex",
        "~/.bun/bin/codex",
        "/Applications/Codex.app/Contents/Resources/codex",
        "~/.volta/bin/codex",
        "/Applications/ChatGPT.app/Contents/Resources/codex",
    ],
    missing: "Codex CLI не найден. Установите его: npm i -g @openai/codex",
};

const AGY_WRAPPER: WrapperSpec = WrapperSpec {
    dir: AGY_DIR,
    backups: AGY_BACKUPS,
    mark_start: AGY_MARK_START,
    mark_end: AGY_MARK_END,
    binary: "agy",
    prefix: "AGY",
    candidates: &[
        "~/.local/bin/agy",
        "/opt/homebrew/bin/agy",
        "/usr/local/bin/agy",
        "~/.antigravity/bin/agy",
        "~/.gemini/antigravity/bin/agy",
        "~/.npm-global/bin/agy",
        "~/.bun/bin/agy",
    ],
    missing: "Antigravity CLI не найден. Установите его: curl -fsSL https://antigravity.google/cli/install.sh | bash",
};

fn wrapper_dir_in(spec: &WrapperSpec, home: &Path) -> PathBuf {
    home.join(spec.dir)
}

fn wrapper_env_path_in(spec: &WrapperSpec, home: &Path) -> PathBuf {
    wrapper_dir_in(spec, home).join("proxy.env")
}

#[cfg(test)]
fn candidate_path(home: &Path, candidate: &str) -> PathBuf {
    match candidate.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(candidate),
    }
}

#[cfg(test)]
fn candidate_paths(spec: &WrapperSpec, home: &Path) -> Vec<PathBuf> {
    spec.candidates
        .iter()
        .map(|candidate| candidate_path(home, candidate))
        .collect()
}

/// Снимает кавычки и экранирование, которые ставит `shell_quote`.
fn shell_unquote(value: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn double_quoted_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
}

/// Путь кандидата для сценария-обёртки: `$HOME` раскрывается в момент запуска.
fn shell_candidate(candidate: &str) -> String {
    match candidate.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME/{}\"", double_quoted_escape(rest)),
        None => format!("\"{}\"", double_quoted_escape(candidate)),
    }
}

/// Сценарий-обёртка: читает настройки и передаёт вызов настоящему бинарнику.
fn wrapper_script(spec: &WrapperSpec) -> String {
    let candidates = spec
        .candidates
        .iter()
        .map(|candidate| shell_candidate(candidate))
        .collect::<Vec<_>>()
        .join(" ");
    let script = r#"#!/bin/sh
# AIAppsProxy: запуск @BIN@ через сохранённый прокси.
# Читает настройки из своего каталога и передаёт все аргументы настоящему @BIN@.

dir="$HOME/@DIR@"
[ -r "$dir/proxy.env" ] && . "$dir/proxy.env"
self="$dir/bin/@BIN@"

# Настоящий @BIN@: PATH без каталога обёртки, затем известные места.
real=""
saved_ifs="$IFS"; IFS=':'
for place in $PATH; do
  if [ -n "$place" ] && [ "$place" != "$dir/bin" ] && [ -x "$place/@BIN@" ] && [ "$place/@BIN@" != "$self" ]; then
    real="$place/@BIN@"
    break
  fi
done
IFS="$saved_ifs"
if [ -z "$real" ]; then
  for place in @CANDIDATES@; do
    if [ -x "$place" ] && [ "$place" != "$self" ]; then
      real="$place"
      break
    fi
  done
fi

if [ -z "$real" ]; then
  echo @MISSING@ >&2
  exit 127
fi

# Прокси не сохранён — запускаем как есть.
[ -n "${@PREFIX@_PROXY_URL:-}" ] || exec "$real" "$@"

skip="${@PREFIX@_NO_PROXY:-localhost,127.0.0.1,::1}"
exec env \
  HTTP_PROXY="${@PREFIX@_PROXY_URL}" HTTPS_PROXY="${@PREFIX@_PROXY_URL}" \
  http_proxy="${@PREFIX@_PROXY_URL}" https_proxy="${@PREFIX@_PROXY_URL}" \
  NO_PROXY="$skip" no_proxy="$skip" \
  "$real" "$@"
"#;
    script
        .replace("@BIN@", spec.binary)
        .replace("@DIR@", spec.dir)
        .replace("@PREFIX@", spec.prefix)
        .replace("@CANDIDATES@", &candidates)
        .replace("@MISSING@", &syscmd::shell_quote(spec.missing))
}

/// Строка для профиля оболочки: ставит каталог обёртки впереди PATH.
/// Если каталог уже попал в хвост PATH (например, через ~/.zshenv до ~/.zshrc),
/// переносит его в начало без дублирования.
fn path_sh(spec: &WrapperSpec) -> String {
    let body = r#"# AIAppsProxy: каталог обёртки @BIN@ идёт в PATH первым.
case "${PATH:-}:" in
  "$HOME/@DIR@/bin:"*) ;;
  *)
    _ai_apps_proxy_bin="$HOME/@DIR@/bin"
    _ai_apps_proxy_new="$_ai_apps_proxy_bin"
    _ai_apps_proxy_rest="${PATH:-}:"
    while [ -n "$_ai_apps_proxy_rest" ]; do
      _ai_apps_proxy_p="${_ai_apps_proxy_rest%%:*}"
      _ai_apps_proxy_rest="${_ai_apps_proxy_rest#*:}"
      if [ -n "$_ai_apps_proxy_p" ] && [ "$_ai_apps_proxy_p" != "$_ai_apps_proxy_bin" ]; then
        _ai_apps_proxy_new="${_ai_apps_proxy_new}:${_ai_apps_proxy_p}"
      fi
    done
    PATH="$_ai_apps_proxy_new"
    export PATH
    unset _ai_apps_proxy_bin _ai_apps_proxy_new _ai_apps_proxy_rest _ai_apps_proxy_p
    ;;
esac
"#;
    body.replace("@BIN@", spec.binary).replace("@DIR@", spec.dir)
}

fn fish_conf_path_in(spec: &WrapperSpec, home: &Path) -> PathBuf {
    home.join(".config/fish/conf.d")
        .join(format!("ai-apps-proxy-{}.fish", spec.binary))
}

fn fish_script(spec: &WrapperSpec) -> String {
    let body = r#"# AIAppsProxy: каталог обёртки @BIN@ идёт в PATH первым.
set -l _ai_apps_proxy_bin "$HOME/@DIR@/bin"
if test (count $PATH) -eq 0; or test "$PATH[1]" != "$_ai_apps_proxy_bin"
    set -l _ai_apps_proxy_rest
    for p in $PATH
        if test "$p" != "$_ai_apps_proxy_bin"
            set -a _ai_apps_proxy_rest "$p"
        end
    end
    set -gx PATH "$_ai_apps_proxy_bin" $_ai_apps_proxy_rest
end
"#;
    body.replace("@BIN@", spec.binary).replace("@DIR@", spec.dir)
}

fn hook_line(spec: &WrapperSpec) -> String {
    format!(
        "[ -f \"$HOME/{}/path.sh\" ] && . \"$HOME/{}/path.sh\"",
        spec.dir, spec.dir
    )
}

fn profile_block(spec: &WrapperSpec) -> String {
    format!("{}\n{}\n{}\n", spec.mark_start, hook_line(spec), spec.mark_end)
}

fn profile_name(file: &Path) -> String {
    file.file_name().and_then(|name| name.to_str()).unwrap_or("profile").to_owned()
}

/// Создаёт обёртку: настройки, сценарий, подключение к профилю оболочки.
fn wrapper_enable_in(
    spec: &WrapperSpec,
    home: &Path,
    saved: &Proxy,
) -> Result<(), String> {
    let dir = wrapper_dir_in(spec, home);
    std::fs::create_dir_all(dir.join("bin"))
        .map_err(|err| format!("Не удалось создать ~/{}: {err}", spec.dir))?;

    let env = format!(
        "{}_PROXY_URL={}\n{}_NO_PROXY={}\n",
        spec.prefix,
        syscmd::shell_quote(&proxy::url(saved)),
        spec.prefix,
        syscmd::shell_quote(NO_PROXY),
    );
    let env_path = wrapper_env_path_in(spec, home);
    config::write_private(&env_path, env.as_bytes(), ENV_MODE)?;
    let wrapper = dir.join("bin").join(spec.binary);
    config::write_private(&wrapper, wrapper_script(spec).as_bytes(), WRAPPER_MODE)
        .map_err(|err| format!("Не удалось создать обёртку: {err}"))?;
    config::write_private(&dir.join("path.sh"), path_sh(spec).as_bytes(), 0o644)?;
    if home.join(".config/fish").is_dir() {
        let fish = fish_conf_path_in(spec, home);
        if let Some(parent) = fish.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Не удалось создать ~/.config/fish/conf.d: {err}"))?;
        }
        config::write_private(&fish, fish_script(spec).as_bytes(), 0o644)?;
    }

    let block = profile_block(spec);
    let mut profiles = shell_files_in(home);
    if profiles.is_empty() {
        // На свежей macOS профилей оболочки ещё нет: создаём ~/.zshrc, а не пропускаем хук.
        profiles.push(home.join(".zshrc"));
    }
    let zshenv = home.join(".zshenv");
    if !profiles.iter().any(|file| file == &zshenv) {
        // Неинтерактивные `zsh -c ...` читают только ~/.zshenv.
        profiles.push(zshenv);
    }
    for file in profiles {
        let label = file_label(&file, home);
        let existed = file.exists();
        let text = if existed {
            std::fs::read_to_string(&file)
                .map_err(|err| format!("Не удалось дописать {label}: {err}"))?
        } else {
            String::new()
        };
        if text.contains(spec.mark_start) {
            continue;
        }
        if existed {
            backup(&file, &home.join(spec.backups), &profile_name(&file))?;
        }
        let mut text = text;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&block);
        let mode = if existed {
            existing_mode(&file, 0o644)
        } else {
            0o644
        };
        config::write_private(&file, text.as_bytes(), mode)
            .map_err(|err| format!("Не удалось дописать {label}: {err}"))?;
    }
    Ok(())
}

/// Убирает блок из файлов оболочки и удаляет каталог обёртки.
fn wrapper_disable_in(spec: &WrapperSpec, home: &Path) -> Result<(), String> {
    for file in shell_files_in(home) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if !text.contains(spec.mark_start) {
            continue;
        }
        backup(&file, &home.join(spec.backups), &profile_name(&file))?;
        config::write_private(
            &file,
            without_block(&text, spec.mark_start, spec.mark_end).as_bytes(),
            existing_mode(&file, 0o644),
        )?;
    }
    let _ = std::fs::remove_file(fish_conf_path_in(spec, home));
    let _ = std::fs::remove_dir_all(wrapper_dir_in(spec, home));
    Ok(())
}

/// Строки от открывающей до закрывающей границы включительно удаляются.
fn without_block(text: &str, start: &str, end: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if !inside && line.trim() == start {
            inside = true;
            continue;
        }
        if inside {
            if line.trim() == end {
                inside = false;
            }
            continue;
        }
        kept.push(line);
    }
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// `<PREFIX>_PROXY_URL` из файла настроек (кавычки сняты).
fn wrapper_saved_url_in(spec: &WrapperSpec, home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(wrapper_env_path_in(spec, home)).ok()?;
    let key = format!("{}_PROXY_URL=", spec.prefix);
    text.lines().find_map(|line| {
        let value = line.strip_prefix(&key)?.trim();
        Some(shell_unquote(value))
    })
}

fn wrapper_state_in(spec: &WrapperSpec, home: &Path, current_proxy: Option<&Proxy>) -> ToolInfo {
    let dir = wrapper_dir_in(spec, home);
    let configured = wrapper_env_path_in(spec, home).is_file()
        && dir.join("bin").join(spec.binary).is_file()
        && dir.join("path.sh").is_file();
    let hook = shell_files_in(home)
        .iter()
        .any(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains(spec.mark_start)))
        || (home.join(".config/fish").is_dir() && fish_conf_path_in(spec, home).is_file());
    let detail = if configured && !hook {
        "обёртка есть, но не подключена в ~/.zshrc".to_owned()
    } else {
        format!("~/{}/bin/{}", spec.dir, spec.binary)
    };
    ToolInfo {
        configured,
        current: configured
            && hook
            && wrapper_saved_url_in(spec, home)
                .is_some_and(|url| current_proxy.is_some_and(|saved| proxy::url(saved) == url)),
        detail: Some(detail),
    }
}

// ---------- Codex CLI ----------

/// Создаёт обёртку Codex CLI: настройки, сценарий, подключение к профилю оболочки.
pub fn codex_cli_enable_in(home: &Path, saved: &Proxy) -> Result<(), String> {
    wrapper_enable_in(&CODEX_WRAPPER, home, saved)
}

/// Убирает блок Codex CLI из файлов оболочки и удаляет каталог обёртки.
pub fn codex_cli_disable_in(home: &Path) -> Result<(), String> {
    wrapper_disable_in(&CODEX_WRAPPER, home)
}

pub fn codex_cli_state_in(home: &Path, current_proxy: Option<&Proxy>) -> ToolInfo {
    wrapper_state_in(&CODEX_WRAPPER, home, current_proxy)
}

pub fn codex_cli_enable() -> Result<(), String> {
    let Some(saved) = config::load()?.proxy else {
        return Err("Сначала сохраните прокси.".into());
    };
    codex_cli_enable_in(&config::home_dir(), &saved)
}

pub fn codex_cli_disable() -> Result<(), String> {
    codex_cli_disable_in(&config::home_dir())
}

pub fn codex_cli_state(current_proxy: Option<&Proxy>) -> ToolInfo {
    codex_cli_state_in(&config::home_dir(), current_proxy)
}

// ---------- Antigravity CLI ----------

/// Создаёт обёртку Antigravity CLI: настройки, сценарий, подключение к профилю оболочки.
pub fn antigravity_cli_enable_in(home: &Path, saved: &Proxy) -> Result<(), String> {
    wrapper_enable_in(&AGY_WRAPPER, home, saved)
}

/// Убирает блок Antigravity CLI из файлов оболочки и удаляет каталог обёртки.
pub fn antigravity_cli_disable_in(home: &Path) -> Result<(), String> {
    wrapper_disable_in(&AGY_WRAPPER, home)
}

pub fn antigravity_cli_state_in(home: &Path, current_proxy: Option<&Proxy>) -> ToolInfo {
    wrapper_state_in(&AGY_WRAPPER, home, current_proxy)
}

pub fn antigravity_cli_enable() -> Result<(), String> {
    let Some(saved) = config::load()?.proxy else {
        return Err("Сначала сохраните прокси.".into());
    };
    antigravity_cli_enable_in(&config::home_dir(), &saved)
}

pub fn antigravity_cli_disable() -> Result<(), String> {
    antigravity_cli_disable_in(&config::home_dir())
}

pub fn antigravity_cli_state(current_proxy: Option<&Proxy>) -> ToolInfo {
    antigravity_cli_state_in(&config::home_dir(), current_proxy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Proxy {
        Proxy {
            host: "h".into(),
            port: 8080,
            user: None,
            pass: None,
            ..Proxy::default()
        }
    }

    /// Свой домашний каталог для теста в общей временной папке.
    fn temp_home(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let home = std::env::temp_dir().join(format!("ai-apps-proxy-tools-test-{}-{index}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn backup_names_carry_a_timestamp() {
        let name = stamped("settings");
        let (prefix, rest) = name.split_once('-').unwrap();
        assert_eq!(prefix, "settings");
        assert!(rest.chars().all(|c| c.is_ascii_digit() || c == '-'));
        assert_eq!(rest.len(), 15);
    }

    // ---------- Claude Code ----------

    #[test]
    fn claude_code_sets_and_removes_https_proxy_keeping_other_keys() {
        let home = temp_home("claude");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let settings = home.join(".claude/settings.json");
        std::fs::write(&settings, "{\n  \"model\": \"opus\",\n  \"env\": {\n    \"FOO\": \"BAR\"\n  },\n  \"zeta\": 1\n}\n").unwrap();

        claude_code_enable_in(&home, &saved()).unwrap();
        let text = std::fs::read_to_string(&settings).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["env"]["HTTPS_PROXY"], "http://h:8080");
        assert_eq!(value["env"]["FOO"], "BAR");
        // Порядок ключей пользователя сохраняется.
        assert!(text.starts_with("{\n  \"model\": \"opus\",\n  \"env\": {\n    \"FOO\": \"BAR\",\n    \"HTTPS_PROXY\": \"http://h:8080\"\n  },\n  \"zeta\": 1\n}\n"), "{text}");
        // Резервная копия сделана.
        let backups: Vec<_> = std::fs::read_dir(home.join(".claude/proxy-backups"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(backups.iter().any(|name| name.starts_with("settings-")), "{backups:?}");
        assert!(claude_code_state_in(&home, Some(&saved())).configured);
        assert!(claude_code_state_in(&home, Some(&saved())).current);

        claude_code_disable_in(&home).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(value["env"], serde_json::json!({ "FOO": "BAR" }), "остальные переменные остаются");
        assert!(!claude_code_state_in(&home, Some(&saved())).configured);

        // Когда env остаётся пустым — удаляется и он.
        std::fs::write(&settings, "{\"model\": \"opus\", \"env\": {\"HTTPS_PROXY\": \"http://x:1\"}}\n").unwrap();
        claude_code_disable_in(&home).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({ "model": "opus" }));
    }

    #[test]
    fn claude_code_creates_settings_when_missing_and_reports_broken_ones() {
        let home = temp_home("claude-missing");
        claude_code_enable_in(&home, &saved()).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(claude_settings_path(&home)).unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({ "env": { "HTTPS_PROXY": "http://h:8080" } }));

        let settings = claude_settings_path(&home);
        std::fs::write(&settings, "[1, 2]\n").unwrap();
        assert_eq!(
            claude_code_enable_in(&home, &saved()).unwrap_err(),
            "В ~/.claude/settings.json не объект JSON — поправьте файл вручную."
        );
        std::fs::write(&settings, "{ не json\n").unwrap();
        assert_eq!(
            claude_code_enable_in(&home, &saved()).unwrap_err(),
            "Файл ~/.claude/settings.json повреждён и не читается — поправьте его или удалите."
        );
        assert_eq!(claude_code_state_in(&home, None).detail.as_deref(), Some("settings.json повреждён"));
    }

    // ---------- Codex CLI ----------

    #[test]
    fn codex_cli_creates_the_wrapper_and_hooks_the_profile() {
        let home = temp_home("codex");
        std::fs::write(home.join(".zshrc"), "export A=1").unwrap();
        std::fs::write(home.join(".bashrc"), "export B=2\n").unwrap();

        codex_cli_enable_in(&home, &saved()).unwrap();

        let dir = wrapper_dir_in(&CODEX_WRAPPER, &home);
        assert_eq!(dir, home.join(".ai-apps-proxy-codex"));
        let env_path = wrapper_env_path_in(&CODEX_WRAPPER, &home);
        assert_eq!(
            std::fs::read_to_string(&env_path).unwrap(),
            "CODEX_PROXY_URL='http://h:8080'\nCODEX_NO_PROXY='localhost,127.0.0.1,::1'\n"
        );
        let block = profile_block(&CODEX_WRAPPER);
        assert_eq!(
            block,
            "# >>> ai-apps-proxy codex >>>\n[ -f \"$HOME/.ai-apps-proxy-codex/path.sh\" ] && . \"$HOME/.ai-apps-proxy-codex/path.sh\"\n# <<< ai-apps-proxy codex <<<\n"
        );
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), format!("export A=1\n{block}"));
        assert_eq!(std::fs::read_to_string(home.join(".bashrc")).unwrap(), format!("export B=2\n{block}"));
        // Файла профиля не было — он не создаётся.
        assert!(!home.join(".profile").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.join("bin/codex")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, WRAPPER_MODE, "обёртка исполняемая");
            let mode = std::fs::metadata(&env_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, ENV_MODE, "proxy.env доступен только владельцу");
        }
        assert!(dir.join("path.sh").is_file());
        let backups: Vec<_> = std::fs::read_dir(home.join(CODEX_BACKUPS))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(backups.iter().any(|name| name.starts_with(".zshrc-")), "{backups:?}");

        // Повторное включение не дублирует блок и не делает новую резервную копию.
        codex_cli_enable_in(&home, &saved()).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), format!("export A=1\n{block}"));
        assert!(!claude_code_state_in(&home, None).configured);
        let state = codex_cli_state_in(&home, Some(&saved()));
        assert!(state.configured && state.current, "{state:?}");

        // Выключение: блок убран, каталог удалён, остальное в профиле как было.
        codex_cli_disable_in(&home).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), "export A=1\n");
        assert_eq!(std::fs::read_to_string(home.join(".bashrc")).unwrap(), "export B=2\n");
        assert!(!dir.exists());
        let state = codex_cli_state_in(&home, Some(&saved()));
        assert!(!state.configured && !state.current);
    }

    // ---------- Antigravity CLI ----------

    #[test]
    fn antigravity_cli_creates_the_wrapper_and_hooks_the_profile() {
        let home = temp_home("agy");
        std::fs::write(home.join(".zshrc"), "export A=1").unwrap();
        std::fs::write(home.join(".bashrc"), "export B=2\n").unwrap();

        antigravity_cli_enable_in(&home, &saved()).unwrap();

        let dir = wrapper_dir_in(&AGY_WRAPPER, &home);
        assert_eq!(dir, home.join(".ai-apps-proxy-agy"));
        let env_path = wrapper_env_path_in(&AGY_WRAPPER, &home);
        assert_eq!(
            std::fs::read_to_string(&env_path).unwrap(),
            "AGY_PROXY_URL='http://h:8080'\nAGY_NO_PROXY='localhost,127.0.0.1,::1'\n"
        );
        let block = profile_block(&AGY_WRAPPER);
        assert_eq!(
            block,
            "# >>> ai-apps-proxy agy >>>\n[ -f \"$HOME/.ai-apps-proxy-agy/path.sh\" ] && . \"$HOME/.ai-apps-proxy-agy/path.sh\"\n# <<< ai-apps-proxy agy <<<\n"
        );
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), format!("export A=1\n{block}"));
        assert_eq!(std::fs::read_to_string(home.join(".bashrc")).unwrap(), format!("export B=2\n{block}"));
        assert!(!home.join(".profile").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.join("bin/agy")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, WRAPPER_MODE, "обёртка исполняемая");
            let mode = std::fs::metadata(&env_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, ENV_MODE, "proxy.env доступен только владельцу");
        }
        assert!(dir.join("path.sh").is_file());
        let backups: Vec<_> = std::fs::read_dir(home.join(AGY_BACKUPS))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(backups.iter().any(|name| name.starts_with(".zshrc-")), "{backups:?}");

        // Повторное включение не дублирует блок.
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), format!("export A=1\n{block}"));
        let state = antigravity_cli_state_in(&home, Some(&saved()));
        assert!(state.configured && state.current, "{state:?}");
        assert_eq!(state.detail.as_deref(), Some("~/.ai-apps-proxy-agy/bin/agy"));

        // Выключение: блок убран, каталог удалён, остальное в профиле как было.
        antigravity_cli_disable_in(&home).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), "export A=1\n");
        assert_eq!(std::fs::read_to_string(home.join(".bashrc")).unwrap(), "export B=2\n");
        assert!(!dir.exists());
        let state = antigravity_cli_state_in(&home, Some(&saved()));
        assert!(!state.configured && !state.current);
    }

    #[test]
    fn wrappers_create_zshrc_when_no_shell_profiles_exist() {
        for (spec, binary) in [(&CODEX_WRAPPER, "codex"), (&AGY_WRAPPER, "agy")] {
            let home = temp_home(&format!("fresh-{binary}"));
            wrapper_enable_in(spec, &home, &saved()).unwrap();

            let zshrc = home.join(".zshrc");
            assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), profile_block(spec));
            let zshenv = home.join(".zshenv");
            assert_eq!(std::fs::read_to_string(&zshenv).unwrap(), profile_block(spec));
            let fish = fish_conf_path_in(spec, &home);
            assert!(!fish.exists(), "fish-конфиг не создаётся без ~/.config/fish");
            assert!(!home.join(".bashrc").exists());
            assert!(!home.join(".profile").exists());
            let state = wrapper_state_in(spec, &home, Some(&saved()));
            assert!(state.configured && state.current, "{state:?}");

            wrapper_disable_in(spec, &home).unwrap();
            assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), "");
            assert_eq!(std::fs::read_to_string(&zshenv).unwrap(), "");
            assert!(!fish.exists());
            assert!(!wrapper_dir_in(spec, &home).exists());
            let state = wrapper_state_in(spec, &home, Some(&saved()));
            assert!(!state.configured && !state.current);
        }
    }

    #[test]
    fn fish_conf_is_written_only_for_existing_fish_dir() {
        let fish_home = temp_home("fish-user");
        std::fs::create_dir_all(fish_home.join(".config/fish")).unwrap();
        wrapper_enable_in(&AGY_WRAPPER, &fish_home, &saved()).unwrap();
        let fish = fish_conf_path_in(&AGY_WRAPPER, &fish_home);
        assert!(fish.is_file(), "{}", fish.display());
        assert!(std::fs::read_to_string(&fish).unwrap().contains(&format!("$HOME/{}/bin", AGY_WRAPPER.dir)));
        wrapper_disable_in(&AGY_WRAPPER, &fish_home).unwrap();
        assert!(!fish.exists());

        let zsh_home = temp_home("zsh-only");
        wrapper_enable_in(&AGY_WRAPPER, &zsh_home, &saved()).unwrap();
        assert!(!fish_conf_path_in(&AGY_WRAPPER, &zsh_home).exists());
        // После снятия блока из обоих zsh-профилей состояние должно сообщить, что хук не подключён.
        std::fs::write(zsh_home.join(".zshrc"), "").unwrap();
        std::fs::write(zsh_home.join(".zshenv"), "").unwrap();
        let state = wrapper_state_in(&AGY_WRAPPER, &zsh_home, Some(&saved()));
        assert!(state.configured, "{state:?}");
        assert!(!state.current, "{state:?}");
        assert_eq!(
            state.detail.as_deref(),
            Some("обёртка есть, но не подключена в ~/.zshrc")
        );
    }

    #[test]
    fn wrapper_state_is_false_when_wrapper_is_partially_removed() {
        let home = temp_home("partial");
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        assert!(antigravity_cli_state_in(&home, Some(&saved())).configured);
        std::fs::remove_file(wrapper_dir_in(&AGY_WRAPPER, &home).join("bin/agy")).unwrap();
        let state = antigravity_cli_state_in(&home, Some(&saved()));
        assert!(!state.configured && !state.current, "{state:?}");
    }

    #[test]
    fn block_removal_keeps_lines_around_it() {
        let text = "before\n# >>> ai-apps-proxy codex >>>\nhook\n# <<< ai-apps-proxy codex <<<\nafter\n";
        assert_eq!(
            without_block(text, CODEX_MARK_START, CODEX_MARK_END),
            "before\nafter\n"
        );
        assert_eq!(
            without_block("only\n", CODEX_MARK_START, CODEX_MARK_END),
            "only\n"
        );
    }

    #[test]
    fn codex_and_agy_blocks_share_one_profile_without_interference() {
        let home = temp_home("both");
        std::fs::write(home.join(".zshrc"), "export A=1\n").unwrap();

        codex_cli_enable_in(&home, &saved()).unwrap();
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        let both = format!(
            "export A=1\n{}{}",
            profile_block(&CODEX_WRAPPER),
            profile_block(&AGY_WRAPPER)
        );
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), both);

        // Повторное включение обоих не дублирует их блоки в общем профиле.
        codex_cli_enable_in(&home, &saved()).unwrap();
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), both);

        // Выключение Antigravity не трогает блок и каталог Codex.
        antigravity_cli_disable_in(&home).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join(".zshrc")).unwrap(),
            format!("export A=1\n{}", profile_block(&CODEX_WRAPPER))
        );
        assert!(home.join(".ai-apps-proxy-codex/proxy.env").is_file());
        assert!(!home.join(".ai-apps-proxy-agy").exists());

        codex_cli_disable_in(&home).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".zshrc")).unwrap(), "export A=1\n");
        assert!(!home.join(".ai-apps-proxy-codex").exists());
    }

    /// Запуск обёртки с данным PATH в чистом окружении: наследованные переменные
    /// прокси (в сеансе владельца их мог поставить другой релей) не мешают проверке.
    fn run_wrapper(spec: &WrapperSpec, home: &Path, path: &Path, args: &[&str]) -> std::process::Output {
        let mut command = std::process::Command::new("/bin/sh");
        command
            .arg(wrapper_dir_in(spec, home).join("bin").join(spec.binary))
            .args(args)
            .env("HOME", home)
            .env("PATH", path)
            .env("NO_PROXY", "")
            .env("no_proxy", "");
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
            command.env_remove(name);
        }
        command.output().unwrap()
    }

    #[test]
    fn wrapper_passes_proxy_variables_to_the_real_codex() {
        let home = temp_home("wrapper");
        let fake_bin = home.join("fake-bin");
        std::fs::create_dir_all(&fake_bin).unwrap();
        // Подставной codex печатает адрес прокси и свои аргументы.
        std::fs::write(fake_bin.join("codex"), "#!/bin/sh\necho \"[$HTTPS_PROXY][$NO_PROXY] $*\"\n").unwrap();
        set_mode(&fake_bin.join("codex"), WRAPPER_MODE).unwrap();
        codex_cli_enable_in(&home, &saved()).unwrap();
        let path = PathBuf::from(format!("{}:/usr/bin:/bin", fake_bin.display()));

        let output = run_wrapper(&CODEX_WRAPPER, &home, &path, &["arg one"]);
        let text = String::from_utf8_lossy(&output.stdout).replace('\n', "");
        assert!(
            output.status.success(),
            "обёртка не запустилась: {:?}; {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(text, "[http://h:8080][localhost,127.0.0.1,::1] arg one");

        // Без сохранённого прокси обёртка просто передаёт вызов.
        std::fs::write(wrapper_env_path_in(&CODEX_WRAPPER, &home), "").unwrap();
        let output = run_wrapper(&CODEX_WRAPPER, &home, &path, &[]);
        let text = String::from_utf8_lossy(&output.stdout).replace('\n', "");
        assert_eq!(text, "[][] ", "переменные прокси не подставляются");

        // path.sh ставит каталог обёртки первым в PATH.
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!(". \"$HOME/{CODEX_DIR}/path.sh\"; printf '%s' \"$PATH\""))
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(text.starts_with(&format!("{}/bin:/usr/bin:/bin", wrapper_dir_in(&CODEX_WRAPPER, &home).display())), "{text}");
    }

    #[test]
    fn wrapper_passes_proxy_variables_to_the_real_agy() {
        let home = temp_home("wrapper-agy");
        let fake_bin = home.join("fake-bin");
        std::fs::create_dir_all(&fake_bin).unwrap();
        std::fs::write(fake_bin.join("agy"), "#!/bin/sh\necho \"[$HTTPS_PROXY][$NO_PROXY] $*\"\n").unwrap();
        set_mode(&fake_bin.join("agy"), WRAPPER_MODE).unwrap();
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        let path = PathBuf::from(format!("{}:/usr/bin:/bin", fake_bin.display()));

        let output = run_wrapper(&AGY_WRAPPER, &home, &path, &["arg one"]);
        let text = String::from_utf8_lossy(&output.stdout).replace('\n', "");
        assert!(
            output.status.success(),
            "обёртка не запустилась: {:?}; {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(text, "[http://h:8080][localhost,127.0.0.1,::1] arg one");

        // path.sh ставит каталог обёртки agy первым в PATH.
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!(". \"$HOME/{AGY_DIR}/path.sh\"; printf '%s' \"$PATH\""))
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(text.starts_with(&format!("{}/bin:/usr/bin:/bin", wrapper_dir_in(&AGY_WRAPPER, &home).display())), "{text}");
    }

    #[test]
    fn path_sh_moves_wrapper_to_front_when_already_later_in_path() {
        let home = temp_home("path-promote");
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        let wrapper_bin = format!("{}/bin", wrapper_dir_in(&AGY_WRAPPER, &home).display());
        let initial_path = format!(
            "{}/.local/bin:/opt/with space/bin:{wrapper_bin}:/usr/bin:{wrapper_bin}:/bin",
            home.display()
        );
        let expected = format!(
            "{wrapper_bin}:{}/.local/bin:/opt/with space/bin:/usr/bin:/bin",
            home.display()
        );

        let mut shells = vec!["/bin/sh"];
        if Path::new("/bin/zsh").is_file() {
            shells.push("/bin/zsh");
        }
        for shell in shells {
            let output = std::process::Command::new(shell)
                .arg("-c")
                .arg(format!("set -u; . \"$HOME/{AGY_DIR}/path.sh\"; printf '%s' \"$PATH\""))
                .env("HOME", &home)
                .env("PATH", &initial_path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{shell} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "shell={shell}");
        }
    }

    #[test]
    fn wrapper_hooks_and_cleans_existing_zprofile() {
        let home = temp_home("zprofile");
        std::fs::write(home.join(".zprofile"), "export PATH=\"$HOME/.local/bin:$PATH\"\n").unwrap();
        std::fs::write(home.join(".zshrc"), "export A=1\n").unwrap();

        antigravity_cli_enable_in(&home, &saved()).unwrap();
        let block = profile_block(&AGY_WRAPPER);
        assert_eq!(
            std::fs::read_to_string(home.join(".zprofile")).unwrap(),
            format!("export PATH=\"$HOME/.local/bin:$PATH\"\n{block}")
        );

        antigravity_cli_disable_in(&home).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join(".zprofile")).unwrap(),
            "export PATH=\"$HOME/.local/bin:$PATH\"\n"
        );
    }

    #[test]
    fn wrapper_exits_with_127_when_codex_is_missing() {
        let home = temp_home("no-codex");
        let empty = home.join("empty-bin");
        std::fs::create_dir_all(&empty).unwrap();
        codex_cli_enable_in(&home, &saved()).unwrap();
        if candidate_paths(&CODEX_WRAPPER, &home).iter().any(|candidate| candidate.is_file()) {
            return; // на этой машине codex стоит в известном месте — сценарий «не найден» не проверить
        }
        let output = run_wrapper(&CODEX_WRAPPER, &home, Path::new(&format!("{}:/usr/bin:/bin", empty.display())), &[]);
        assert_eq!(output.status.code(), Some(127), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Codex CLI не найден"));
    }

    #[test]
    fn wrapper_exits_with_127_when_agy_is_missing() {
        let home = temp_home("no-agy");
        let empty = home.join("empty-bin");
        std::fs::create_dir_all(&empty).unwrap();
        antigravity_cli_enable_in(&home, &saved()).unwrap();
        if candidate_paths(&AGY_WRAPPER, &home).iter().any(|candidate| candidate.is_file()) {
            return; // на этой машине agy стоит в известном месте — сценарий «не найден» не проверить
        }
        let output = run_wrapper(&AGY_WRAPPER, &home, Path::new(&format!("{}:/usr/bin:/bin", empty.display())), &[]);
        assert_eq!(output.status.code(), Some(127), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), AGY_WRAPPER.missing);
    }

    #[test]
    fn wrapper_quotes_special_characters_and_paths_with_spaces() {
        let home = temp_home("quotes with space");
        std::fs::write(home.join(".zshrc"), "").unwrap();
        let fake_bin = home.join("fake bin");
        std::fs::create_dir_all(&fake_bin).unwrap();
        std::fs::write(fake_bin.join("agy"), "#!/bin/sh\necho \"[$HTTPS_PROXY][$NO_PROXY]\"\n").unwrap();
        set_mode(&fake_bin.join("agy"), WRAPPER_MODE).unwrap();
        let complex = Proxy {
            host: "h$'x".into(),
            port: 8080,
            user: Some("u".into()),
            pass: Some("p $&;#!'\"".into()),

            ..Proxy::default()
        };
        antigravity_cli_enable_in(&home, &complex).unwrap();

        let env_path = wrapper_env_path_in(&AGY_WRAPPER, &home);
        assert_eq!(
            std::fs::read_to_string(&env_path).unwrap(),
            format!(
                "AGY_PROXY_URL={}\nAGY_NO_PROXY={}\n",
                syscmd::shell_quote(&proxy::url(&complex)),
                syscmd::shell_quote(NO_PROXY),
            )
        );
        let output = run_wrapper(
            &AGY_WRAPPER,
            &home,
            Path::new(&format!("{}:/usr/bin:/bin", fake_bin.display())),
            &[],
        );
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace('\n', ""),
            format!("[{}][{}]", proxy::url(&complex), NO_PROXY)
        );
        let state = antigravity_cli_state_in(&home, Some(&complex));
        assert!(state.configured && state.current, "{state:?}");
    }

    #[cfg(unix)]
    #[test]
    fn claude_settings_with_password_are_private_and_backups_dir_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = temp_home("claude-private");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let settings = claude_settings_path(&home);
        std::fs::write(&settings, "{\"model\": \"opus\"}\n").unwrap();
        std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o644)).unwrap();
        let private = Proxy {
            host: "h".into(),
            port: 8080,
            user: Some("u".into()),
            pass: Some("secret".into()),

            ..Proxy::default()
        };
        claude_code_enable_in(&home, &private).unwrap();
        assert_eq!(std::fs::metadata(&settings).unwrap().permissions().mode() & 0o777, 0o600);
        let backups = home.join(".claude/proxy-backups");
        assert_eq!(std::fs::metadata(&backups).unwrap().permissions().mode() & 0o777, 0o700);

        // Без пароля права исходного файла сохраняются.
        std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o640)).unwrap();
        claude_code_enable_in(&home, &saved()).unwrap();
        assert_eq!(std::fs::metadata(&settings).unwrap().permissions().mode() & 0o777, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn wrapper_writes_through_a_profile_symlink_and_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = temp_home("symlink-profile");
        std::fs::create_dir_all(home.join("dotfiles")).unwrap();
        let target = home.join("dotfiles/zshrc");
        std::fs::write(&target, "export A=1\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        let profile = home.join(".zshrc");
        std::os::unix::fs::symlink(&target, &profile).unwrap();

        codex_cli_enable_in(&home, &saved()).unwrap();
        assert!(std::fs::symlink_metadata(&profile).unwrap().file_type().is_symlink());
        assert!(std::fs::read_to_string(&target).unwrap().contains(CODEX_MARK_START));
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o640);

        codex_cli_disable_in(&home).unwrap();
        assert!(std::fs::symlink_metadata(&profile).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "export A=1\n");
    }

    #[test]
    fn backups_keep_only_the_last_five() {
        let home = temp_home("backups");
        let dir = home.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        let source = home.join("settings.json");
        std::fs::write(&source, "current\n").unwrap();
        for index in 0..6 {
            std::fs::write(dir.join(format!("settings-20000101-00000{index}")), "old\n").unwrap();
        }
        backup(&source, &dir, "settings").unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(!names.iter().any(|name| name.ends_with("000000") || name.ends_with("000001")), "{names:?}");
    }

    #[test]
    fn backups_within_one_second_do_not_overwrite_each_other() {
        let home = temp_home("backup-same-second");
        let dir = home.join("backups");
        let source = home.join("settings.json");
        std::fs::write(&source, "current\n").unwrap();
        backup(&source, &dir, "settings").unwrap();
        backup(&source, &dir, "settings").unwrap();
        let count = std::fs::read_dir(&dir).unwrap().flatten().count();
        assert_eq!(count, 2, "две копии подряд сохраняются обе");
    }
}
