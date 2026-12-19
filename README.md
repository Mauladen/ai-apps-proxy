# AIAppsProxy

Локальный релей: избранные программы и инструменты терминала идут через сохранённый HTTP-прокси.
Устройство программы описано в [MECHANICS.md](MECHANICS.md).

Окно — веб-страница на React в Tauri 2 (`src/`). Логика — Rust (`src-tauri/src/core/`).

## Что нужно

- Rust stable и cargo.
- bun.
- Xcode Command Line Tools.

## Разработка

1. Установите зависимости фронтенда: `bun install`.
2. Запустите окно: `bun tauri dev`.

Это окно работает с настоящей системой. Чтобы ничего не менять, задайте переменную `AI_APPS_PROXY_DEMO`:

```sh
AI_APPS_PROXY_DEMO=warn bun tauri dev
```

Виды: `form`, `view`, `ok`, `warn`, `legacy`, `tools`, `toast`, `dialog`, `diagnostics`. Переменная `AI_APPS_PROXY_THEME=dark` или `light` задаёт тему окна.

Приложение живёт в статус-баре macOS: закрытие окна скрывает его, левый клик по иконке показывает или скрывает окно, правый открывает меню. Автозапуск при входе включается в разделе «Приложение» или в меню статус-бара.

В окне можно скопировать диагностику, а в меню статус-бара открыть логи.

Чтобы открыть только интерфейс в браузере, запустите `bun run dev` и откройте `http://localhost:1420/?demo=ok`.
Браузер работает на моке, Rust не запускается. Параметр `delay` задаёт задержку ответа в миллисекундах: `?demo=ok&delay=0`.

## Проверки

Впервые установите браузер для снимков: `bunx playwright install webkit`.

| Команда                                      | Что проверяет                                                                                         |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `bun run test`                               | логику окна (`reduce`, `runAction`) и мок, Vitest                                                     |
| `bun run typecheck`                          | типы TypeScript, в том числе фикстуры демо-режима                                                     |
| `bun run e2e`                                | снимки 9 видов × 2 темы, поведение окна и запуск собранного `dist/` под CSP окна, Playwright в WebKit |
| `cd src-tauri && cargo test`                 | ядро на Rust и актуальность фикстур                                                                   |
| `cd src-tauri && cargo clippy --all-targets` | предупреждения линтера в Rust                                                                         |

Фикстуры `src-tauri/fixtures/demo/*.json` порождает Rust-тест. Если вы изменили модель, обновите их командой `UPDATE_FIXTURES=1 cargo test` в `src-tauri`, затем запустите `bun run typecheck`.

Эталоны снимков лежат в `e2e/screens.spec.ts-snapshots/`. После сознательного изменения вёрстки перезапишите их и просмотрите изменения в git: `bunx playwright test --update-snapshots=all`.

## Сборка

```sh
bun tauri build --target aarch64-apple-darwin
```

Результат не подписан:

- `src-tauri/target/aarch64-apple-darwin/release/bundle/macos/AIAppsProxy.app`
- `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/AIAppsProxy_0.1.0_aarch64.dmg`

Сборка DMG расставляет значки через Finder. Если у терминала нет разрешения «Автоматизация → Finder», шаг DMG падает с ошибкой `Время AppleEvent истекло (-1712)`. Тогда соберите DMG без расстановки значков:

```sh
CI=true bun tauri build --target aarch64-apple-darwin
```

## Релиз

Релиз запускает `.github/workflows/release.yml` по тегу `v<version>`.
Тег должен совпадать с `version` из `src-tauri/tauri.conf.json` и `src-tauri/Cargo.toml`.
CI прогоняет проверки (без `e2e/screens.spec.ts`) и публикует неподписанный `AIAppsProxy_<version>_aarch64.dmg` в GitHub Releases.

## Homebrew

Cask лежит в `Casks/ai-apps-proxy.rb`. `brew uninstall --zap` вместе с приложением убирает
системный автопрокси, переменные launchd, LaunchAgents, обёртки Codex CLI и Antigravity CLI,
блоки в профилях оболочки, `env.HTTPS_PROXY` в `~/.claude/settings.json` и каталоги данных.
Если маршруты были включены, macOS спросит пароль администратора, чтобы вернуть прежнюю
автонастройку сети.

```sh
brew tap Mauladen/ai-apps-proxy https://github.com/Mauladen/ai-apps-proxy
brew trust Mauladen/ai-apps-proxy
brew install --cask ai-apps-proxy

brew uninstall --zap --cask ai-apps-proxy
```

После релиза `release.yml` сам подставляет версию и sha256 скачанного DMG в cask на `main`.

## Команды командной строки

Тот же бинарник работает и без окна. Внутри `.app` он лежит в `Contents/MacOS/`.

| Команда                       | Что делает                                      |
| ----------------------------- | ----------------------------------------------- |
| `ai-apps-proxy state`         | печатает состояние в JSON                       |
| `ai-apps-proxy check`         | проверяет прокси и печатает отчёт               |
| `ai-apps-proxy relay-service` | служба релея под launchd                        |
| `ai-apps-proxy relay [порт]`  | разовый релей в этом процессе                   |
| `ai-apps-proxy cleanup`       | убирает системные настройки и файлы приложения   |
