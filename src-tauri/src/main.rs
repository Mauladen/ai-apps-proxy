//! Точка входа: команды командной строки (`relay-service`, `state`, `check`, `relay [порт]`,
//! `cleanup`) или окно на Tauri.

mod commands;
mod core;
mod model;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // Команды командной строки — как у оригинала (`run` 0x10029f288).
        Some("relay-service") => return ExitCode::from(core::relay::service_main().clamp(0, 255) as u8),
        Some("cleanup") => {
            return match core::cleanup() {
                Ok(()) => {
                    println!("AIAppsProxy: системные настройки и файлы приложения удалены.");
                    ExitCode::SUCCESS
                }
                Err(text) => {
                    eprintln!("{text}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("state") => {
            match serde_json::to_string_pretty(&core::get_state()) {
                Ok(text) => println!("{text}"),
                Err(err) => eprintln!("{err}"),
            }
            return ExitCode::SUCCESS;
        }
        Some("check") => {
            match core::config::load() {
                Ok(config) if config.proxy.is_none() => {
                    eprintln!("прокси не задан");
                    return ExitCode::FAILURE;
                }
                Err(text) => {
                    eprintln!("{text}");
                    return ExitCode::FAILURE;
                }
                Ok(_) => {}
            }
            match core::check_proxy() {
                Ok(report) => println!("{}", report.to_json()),
                Err(text) => {
                    eprintln!("{text}");
                    return ExitCode::FAILURE;
                }
            }
            return ExitCode::SUCCESS;
        }
        Some("relay") => {
            let port = args.get(1).and_then(|word| word.parse::<u16>().ok());
            return ExitCode::from(core::relay::cli_main(port).clamp(0, 255) as u8);
        }
        _ => {} // в т.ч. `-psn_…` от Finder на старых macOS
    }
    let start_hidden = args.iter().any(|arg| arg == "--hidden");
    commands::run(start_hidden);
    ExitCode::SUCCESS
}
