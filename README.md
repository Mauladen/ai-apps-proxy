# AIAppsProxy

Локальный релей для AI-приложений и терминальных AI-инструментов на macOS.
Избранные программы идут через сохранённый HTTP или SOCKS5-прокси, остальной трафик системы приложение не проксирует.

Приложение работает в статус-баре macOS. Окно на React и TypeScript живёт в Tauri 2, логика, релей и системные операции написаны на Rust (`src-tauri/src/core/`).

## Возможности

- Профили прокси: HTTP/HTTPS и SOCKS5 (`socks5://`, `socks5h://`), логин и пароль, выбор активного сервера.
- Маршрутизация AI-приложений через локальный релей: Claude Desktop, Codex, Antigravity, Antigravity IDE и Dictator.
- Инструменты терминала: Claude Code (`~/.claude/settings.json`), Codex CLI и Antigravity CLI (PATH-обёртки в отдельных каталогах).
- Проверка прокси: связь, IP, страна, доступность Anthropic, claude.ai, OpenAI и Google.
- Системная автонастройка прокси через PAC-файл и LaunchAgent релея, переменные окружения launchd для Codex и Antigravity.
- Автозапуск при входе, меню в статус-баре, логи и копирование диагностики без паролей.
- HTTPS-прокси не расшифровывается: релей работает как TCP-туннель и не подменяет сертификаты.

## Требования

- macOS 12 или новее.
- Rust stable и cargo.
- bun.
- Xcode Command Line Tools.

## Разработка

```sh
bun install
bun tauri dev
```

Окно работает с настоящей системой. Чтобы ничего не менять, включите демо-режим:

```sh
AI_APPS_PROXY_DEMO=warn bun tauri dev
```

Виды демо-режима: `form`, `view`, `ok`, `warn`, `legacy`, `tools`, `toast`, `dialog`, `diagnostics`, `settings`.
Переменная `AI_APPS_PROXY_THEME=dark` или `light` задаёт тему окна. В демо-режиме окно ничего не меняет в системе.

Только интерфейс в браузере, без Rust и без мока системы:

```sh
bun run dev
```

Откройте `http://localhost:1420/?demo=ok`; параметр `delay` задаёт задержку ответа мока в миллисекундах.

### Как устроено

- Настройки лежат в `~/Library/Application Support/AIAppsProxy/config.json` с правами `0600`: `proxy`, `routed`, `service_port`, `profiles`, `active_profile_id`.
- Релей слушает `127.0.0.1` на порту `8907` (или первом свободном из следующих 12). Он отправляет домены включённых программ через сохранённый прокси, а остальные адреса пускает напрямую.
- LaunchAgent релея называется `local.ai-apps-proxy.relay`, автозапуск приложения — `local.ai-apps-proxy.app`.
- Пароль хранится в `config.json` открытым текстом и доступен только владельцу файла. В окно, CLI `state` и диагностику пароль не попадает.
- Приложение обслуживает только перечисленные AI-приложения и инструменты. Поддержка произвольных программ и других протоколов не планируется.

## Команды командной строки

Тот же бинарник работает без окна; внутри `.app` он лежит в `Contents/MacOS/`.

| Команда                       | Что делает                                          |
| ----------------------------- | --------------------------------------------------- |
| `ai-apps-proxy state`         | печатает состояние в JSON без паролей               |
| `ai-apps-proxy check`         | проверяет сохранённый прокси и печатает отчёт       |
| `ai-apps-proxy relay-service` | служба релея под launchd                            |
| `ai-apps-proxy relay [порт]`  | разовый релей в этом процессе                       |
| `ai-apps-proxy cleanup`       | убирает системные настройки и файлы приложения      |

## Проверки

Впервые установите браузер для снимков: `bunx playwright install webkit`.

| Команда                                      | Что проверяет                                                                 |
| -------------------------------------------- | ----------------------------------------------------------------------------- |
| `bun run test`                               | логика окна, мок и буфер обмена, Vitest                                        |
| `bun run test:coverage`                      | то же с порогами покрытия по `src/state` и `src/ipc`                            |
| `bun run typecheck`                          | типы TypeScript, в том числе фикстуры демо-режима                               |
| `bun run e2e`                                | снимки видов, поведение окна и запуск собранного `dist/` под CSP, Playwright    |
| `cargo test` из `src-tauri`                  | ядро на Rust: прокси, релей, проверки, служба, инструменты и фикстуры           |
| `cargo clippy --all-targets -- -D warnings`  | предупреждения линтера Rust                                                     |
| `bun scripts/check-rust-coverage.mjs`        | покрытие Rust по порогам критичных модулей (нужен `cargo-llvm-cov`)              |

Фикстуры `src-tauri/fixtures/demo/*.json` порождает Rust-тест. После изменения модели обновите их командой `UPDATE_FIXTURES=1 cargo test` в `src-tauri`, затем выполните `bun run typecheck`.

Эталоны снимков лежат в `e2e/screens.spec.ts-snapshots/`. Они сняты в WebKit локальной macOS и не запускаются в CI из-за различий рендера шрифтов на runner. После сознательного изменения вёрстки перезапишите их и просмотрите изменения в git: `bunx playwright test --update-snapshots=all`.

Тесты ядра не должны вызывать настоящие `networksetup`, `launchctl`, `osascript` и не должны писать в домашний каталог. Для временных файлов используйте каталоги из `std::env::temp_dir()`, для системных команд — планы и внедряемые заглушки.

## CI и релиз

`.github/workflows/ci.yml` запускается на `push` в `main`, на `pull_request` и по вызову из релиза. Он проверяет типы, тесты с покрытием, сборку фронтенда, покрытие Rust, clippy, Playwright `behavior` и `csp`, а отчёты покрытия кладёт в артефакт `coverage`.

Релиз запускает `.github/workflows/release.yml` по тегу `v<version>`. Тег должен совпадать с `version` в `src-tauri/tauri.conf.json` и `src-tauri/Cargo.toml`. Сначала проходит CI, затем собирается неподписанный `AIAppsProxy_<version>_aarch64.dmg`, публикуется в GitHub Releases, а версия и sha256 обновляются в `Casks/ai-apps-proxy.rb` на `main`.

## Сборка вручную

```sh
bun tauri build --target aarch64-apple-darwin
```

Результат не подписан:

- `src-tauri/target/aarch64-apple-darwin/release/bundle/macos/AIAppsProxy.app`
- `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/AIAppsProxy_<version>_aarch64.dmg`

Сборка DMG расставляет значки через Finder. Если у терминала нет разрешения «Автоматизация → Finder», шаг DMG падает с ошибкой `Время AppleEvent истекло (-1712)`. Тогда соберите DMG без расстановки значков:

```sh
CI=true bun tauri build --target aarch64-apple-darwin
```

## Homebrew

Cask лежит в `Casks/ai-apps-proxy.rb`. `brew uninstall --zap` вместе с приложением убирает системный автопрокси, переменные launchd, LaunchAgents, обёртки Codex CLI и Antigravity CLI, блоки в профилях оболочки, `env.HTTPS_PROXY` в `~/.claude/settings.json` и каталоги данных. Если маршруты были включены, macOS спросит пароль администратора, чтобы вернуть прежнюю автонастройку сети.

```sh
brew tap Mauladen/ai-apps-proxy https://github.com/Mauladen/ai-apps-proxy
brew trust Mauladen/ai-apps-proxy
brew install --cask ai-apps-proxy

brew uninstall --zap --cask ai-apps-proxy
```

## Документация

- [DESIGN.md](DESIGN.md) — дизайн-система окна.
- [AGENTS.md](AGENTS.md) — правила и команды для разработчиков и кодовых агентов.
