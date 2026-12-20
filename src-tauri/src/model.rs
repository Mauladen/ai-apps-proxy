//! Данные, которыми обмениваются логика и окно: ответы команд `get_state`
//! и `check_proxy`.

use serde::{Deserialize, Serialize};

/// Тип прокси.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    #[default]
    Http,
    Socks5,
}

/// Сохранённый прокси.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub protocol: ProxyProtocol,
    /// Пароль сохранён в настройках; окну сам пароль не отдаётся.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_password: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<String>,
}

/// Профиль сервера в списке настроек.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyProfile {
    pub id: String,
    pub proxy: Proxy,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub latency_ms: Option<u32>,
}

/// Черновик профиля из формы «Настройка прокси».
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyDraft {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub protocol: ProxyProtocol,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub pass: Option<String>,
    #[serde(default)]
    pub keep_password: bool,
}

/// Настройки от прежней установки (только адрес, без логина).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyProxy {
    pub host: String,
    pub port: u16,
}

/// Одна программа из списка.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub running: bool,
    pub routed: bool,
    /// Имя проверки, по которой программа получает предупреждение «Не та страна».
    pub check: String,
    /// PNG-иконка программы 128 px как `data:image/png;base64,…`.
    #[serde(default)]
    pub icon: Option<String>,
}

/// Состояние релея и системного прокси.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub active: bool,
    pub up: bool,
    /// Порт локального релея.
    pub port: u16,
    /// На всех ли сетевых службах стоит наш PAC.
    pub pac_ok: bool,
    /// Сетевые службы, где уже стоит чужой прокси (обычно его ставит VPN).
    pub conflicts: Vec<String>,
    /// LaunchAgent релея указывает на старый путь установки.
    #[serde(default)]
    pub agent_stale: bool,
}

/// Состояние инструмента терминала.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub configured: bool,
    /// Настройки указывают на текущий сохранённый прокси.
    #[serde(default)]
    pub current: bool,
    /// Где настройки инструмента; если обёртка есть, но не подключена к профилю
    /// оболочки, — пояснение об этом.
    #[serde(default)]
    pub detail: Option<String>,
}

/// Ответ `get_state`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub proxy: Option<Proxy>,
    #[serde(default)]
    pub legacy: Option<LegacyProxy>,
    #[serde(default)]
    pub apps: Vec<AppInfo>,
    #[serde(default)]
    pub service: ServiceInfo,
    #[serde(default)]
    pub claude_code: ToolInfo,
    #[serde(default)]
    pub codex_cli: ToolInfo,
    #[serde(default)]
    pub antigravity_cli: ToolInfo,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub profiles: Vec<ProxyProfile>,
    #[serde(default)]
    pub active_profile_id: Option<String>,
}

impl AppState {
    /// Пароли не покидают ядро: окно, CLI `state` и диагностика получают только признак пароля.
    pub fn hide_passwords(&mut self) {
        if let Some(proxy) = self.proxy.as_mut() {
            proxy.hide_password();
        }
        for profile in &mut self.profiles {
            profile.proxy.hide_password();
        }
    }
}

/// Связь с прокси (`link` в отчёте проверки).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    #[default]
    Ok,
    /// `407`: неверный логин или пароль.
    Auth,
    /// Иной ответ прокси.
    Refused,
    /// Нет связи, нет ответа, соединение закрыто.
    Unreachable,
}

/// Итог одной проверки сервиса.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    #[default]
    Ok,
    /// Сервис не обслуживает страну этого IP.
    Region,
    /// Запрос не дошёл до сервиса.
    Unreachable,
    /// Проверка не проводилась (прокси не отвечает).
    Skipped,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub verdict: Verdict,
    /// Код HTTP-ответа текстом.
    #[serde(default)]
    pub code: Option<String>,
    /// Пояснение: текст «Через прокси до … не достучаться», название страны или `location`.
    #[serde(default)]
    pub note: Option<String>,
}

impl Proxy {
    /// Убирает пароль из копии для окна, CLI и диагностики, сохраняя признак «пароль сохранён».
    pub fn hide_password(&mut self) {
        if self.pass.as_deref().is_some_and(|pass| !pass.is_empty()) {
            self.has_password = true;
        }
        self.pass = None;
    }
}

impl Check {
    pub fn ok(code: u16) -> Self {
        Self {
            verdict: Verdict::Ok,
            code: Some(code.to_string()),
            note: None,
        }
    }

    pub fn region(code: u16, note: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Region,
            code: Some(code.to_string()),
            note: Some(note.into()),
        }
    }

    pub fn unreachable(note: impl Into<String>) -> Self {
        Self {
            verdict: Verdict::Unreachable,
            code: None,
            note: Some(note.into()),
        }
    }
}

/// Результат `check_proxy`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub link: Link,
    /// Пояснение к связи («Прокси не ответил» и т. п.).
    #[serde(default)]
    pub link_note: String,
    #[serde(default)]
    pub ip: String,
    /// Двухбуквенный код страны.
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub anthropic: Check,
    #[serde(default)]
    pub claude_ai: Check,
    #[serde(default)]
    pub openai: Check,
    #[serde(default)]
    pub google: Check,
    #[serde(default)]
    pub latency_ms: Option<u32>,
}

impl Report {
    /// Отчёт, когда прокси не ответил: всё пустое.
    pub fn failed(link: Link, link_note: impl Into<String>) -> Self {
        Self {
            link,
            link_note: link_note.into(),
            ..Self::skipped()
        }
    }

    fn skipped() -> Self {
        Self {
            anthropic: Check {
                verdict: Verdict::Skipped,
                ..Check::default()
            },
            claude_ai: Check {
                verdict: Verdict::Skipped,
                ..Check::default()
            },
            openai: Check {
                verdict: Verdict::Skipped,
                ..Check::default()
            },
            google: Check {
                verdict: Verdict::Skipped,
                ..Check::default()
            },
            ..Self::default()
        }
    }

    /// Сериализация в JSON для `check` и совместимых отчётов.
    pub fn to_json(&self) -> String {
        fn text(value: &str) -> String {
            serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
        }
        let one = |check: &Check| {
            let verdict = match check.verdict {
                Verdict::Ok => "ok".to_owned(),
                Verdict::Region => "region".to_owned(),
                Verdict::Unreachable => check.note.clone().unwrap_or_default(),
                Verdict::Skipped => String::new(),
            };
            format!(
                "{{\"verdict\":{},\"code\":{},\"note\":{}}}",
                text(&verdict),
                text(check.code.as_deref().unwrap_or("")),
                text(check.note.as_deref().unwrap_or(""))
            )
        };
        let link = match self.link {
            Link::Ok => "ok",
            Link::Auth => "auth",
            Link::Refused => "refused",
            Link::Unreachable => "unreachable",
        };
        format!(
            "{{\"link\":{},\"link_note\":{},\"ip\":{},\"country\":{},\"anthropic\":{},\"claude_ai\":{},\"openai\":{},\"google\":{}}}",
            text(link),
            text(&self.link_note),
            text(&self.ip),
            text(&self.country),
            one(&self.anthropic),
            one(&self.claude_ai),
            one(&self.openai),
            one(&self.google)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_passwords_keeps_login_and_password_flag_but_removes_secret() {
        let mut state = AppState {
            proxy: Some(Proxy {
                host: "proxy.example".into(),
                port: 8080,
                user: Some("alice".into()),
                pass: Some("secret".into()),
                ..Proxy::default()
            }),
            profiles: vec![ProxyProfile {
                id: "p1".into(),
                proxy: Proxy {
                    host: "second.example".into(),
                    port: 1080,
                    protocol: ProxyProtocol::Socks5,
                    user: Some("bob".into()),
                    pass: Some("top-secret".into()),
                    ..Proxy::default()
                },
                country: None,
                latency_ms: None,
            }],
            ..AppState::default()
        };

        state.hide_passwords();

        let proxy = state.proxy.as_ref().unwrap();
        assert_eq!(proxy.user.as_deref(), Some("alice"));
        assert!(proxy.pass.is_none());
        assert!(proxy.has_password);
        let profile = &state.profiles[0].proxy;
        assert_eq!(profile.user.as_deref(), Some("bob"));
        assert!(profile.pass.is_none());
        assert!(profile.has_password);

        let json = serde_json::to_string(&state).unwrap();
        assert!(!json.contains("secret"), "{json}");
        assert!(!json.contains("top-secret"), "{json}");
        assert!(json.contains("\"has_password\":true"), "{json}");
    }

    #[test]
    fn hide_passwords_clears_an_empty_password_without_marking_it_saved() {
        let mut state = AppState {
            proxy: Some(Proxy {
                host: "proxy.example".into(),
                port: 8080,
                pass: Some(String::new()),
                ..Proxy::default()
            }),
            ..AppState::default()
        };
        state.hide_passwords();
        let proxy = state.proxy.as_ref().unwrap();
        assert!(proxy.pass.is_none());
        assert!(!proxy.has_password);
    }
}
