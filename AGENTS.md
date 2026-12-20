# AGENTS.md

Правила для кодовых агентов и разработчиков в репозитории AIAppsProxy.

## Что это

Локальный прокси-релей для AI-приложений macOS: Tauri 2, Rust-ядро, React и TypeScript в окне. Приложение работает только со своим списком AI-приложений и инструментов. Не добавляйте поддержку других приложений, новые протоколы и функции без явной задачи.

Перед изменениями прочитайте [README.md](README.md); дизайн-токены и компоненты описаны в [DESIGN.md](DESIGN.md).

## Структура

- `src-tauri/src/core/` — логика без окна: `proxy` (разбор строки), `config` (настройки), `relay` (локальный HTTP-релей), `checks` (проверка прокси), `service` (launchd, PAC, networksetup), `tools` (Claude Code, Codex CLI, Antigravity CLI), `apps`, `cleanup`, `autostart`, `syscmd`.
- `src-tauri/src/model.rs` — общие типы IPC. `src-tauri/src/commands.rs` — команды Tauri, трей, окно.
- `src/state/controller.ts` — чистая логика окна (`reduce`, `runAction`). `src/state/useController.ts` — React-хук.
- `src/ipc/` — мост к Tauri и браузерный мок (`mock.ts`), фикстуры демо-режима.
- `src/components/` — компоненты окна, `src/styles/tokens.css` — дизайн-токены.
- `e2e/` — Playwright: поведение, CSP, локальные снимки экранов.
- `scripts/check-rust-coverage.mjs` — пороги покрытия Rust по модулям.
- `src-tauri/fixtures/demo/` — образцы для демо-режима, их порождает Rust-тест.

## Команды

```sh
bun install
bun tauri dev                         # окно на настоящей системе
AI_APPS_PROXY_DEMO=warn bun tauri dev # окно без изменений в системе
bun run dev                           # только UI в браузере на моке
bun run typecheck
bun run test
bun run test:coverage
bun run e2e
```

Из `src-tauri/`:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
UPDATE_FIXTURES=1 cargo test          # пересобрать fixtures/demo после изменения модели
```

Покрытие Rust: `bun scripts/check-rust-coverage.mjs` (нужен `cargo-llvm-cov`).

## Правила

- Тесты — поведенческие: проверяйте наблюдаемый результат, а не внутренние вызовы. Каждое исправление ошибки начинайте с теста, который падает на старом коде.
- Никаких реальных системных изменений в тестах: не вызывайте `networksetup`, `launchctl`, `osascript` и не пишите в настоящий `$HOME`. Передавайте пути и системные операции явно, используйте временные каталоги в `std::env::temp_dir()` и подставные серверы или заглушки. Функции с суффиксом `_in` и `*_at` существуют для этого.
- Пароли не должны покидать ядро: `core::get_state()` вызывает `AppState::hide_passwords()`, а диагностика дополнительно убирает логин. Не выводите `pass` в JSON, логах, ошибках и тестовых сообщениях. Новые тесты на состояние и диагностику должны проверять отсутствие секретов.
- Покрытие закреплено порогами в `vite.config.ts` и `scripts/check-rust-coverage.mjs`. При изменении кода не опускайте покрытие ниже порога; для новых функций добавляйте тесты. Понижать порог можно только осознанно вместе с причиной в описании изменения.
- После изменения `model.rs`, `demo.rs` или демо-фикстур выполните `UPDATE_FIXTURES=1 cargo test` в `src-tauri` и `bun run typecheck`.
- Эталоны `e2e/screens.spec.ts` сняты локально и в CI не запускаются. После изменения вёрстки обновите их командой `bunx playwright test --update-snapshots=all` и просмотрите diff. В CI работают `behavior.spec.ts` и `csp.spec.ts`.
- Обновляйте [README.md](README.md) и [DESIGN.md](DESIGN.md) вместе с изменением поведения, команд или оформления. Не возвращайте ссылки на старую механику и адреса декомпилированного приложения.
- Сообщения интерфейса, ошибки и комментарии в проекте — на русском языке. В коде и документации не оставляйте упоминаний старого приложения и вымышленных адресов.
