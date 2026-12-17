//! Запуск системных программ (networksetup, launchctl, osascript, mdfind…) с
//! перехватом вывода. Пути — абсолютные: службу запускает launchd без PATH.

use std::process::{Command, Output};
use std::time::Duration;

/// Предел времени для коротких системных команд.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// Результат команды.
pub struct Run {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn ok(&self) -> bool {
        self.status == 0
    }

    /// stdout без крайних пробельных символов.
    pub fn out(&self) -> String {
        self.stdout.trim().to_owned()
    }
}

fn decode(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).replace("\r\n", "\n")
}

fn to_run(output: Output) -> Run {
    Run {
        status: output.status.code().unwrap_or(-1),
        stdout: decode(output.stdout),
        stderr: decode(output.stderr),
    }
}

/// Запускает программу и ждёт её завершения.
pub fn run(program: &str, args: &[&str]) -> Result<Run, String> {
    Command::new(program)
        .args(args)
        .output()
        .map(to_run)
        .map_err(|err| format!("{program}: {err}"))
}

/// Запускает программу с ограничением по времени; по истечении — убивает её.
pub fn run_with_timeout(program: &str, args: &[&str], timeout: Duration) -> Result<Run, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = stdout.read_to_end(&mut bytes);
        }
        bytes
    });
    let err_reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut bytes);
        }
        bytes
    });
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(Run {
                    status: status.code().unwrap_or(-1),
                    stdout: decode(stdout),
                    stderr: decode(stderr),
                });
            }
            Ok(None) => {}
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("{program}: {err}"));
            }
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_reader.join();
            let _ = err_reader.join();
            return Err(format!("{program}: не завершилась за {} мс", timeout.as_millis()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `/usr/sbin/networksetup <args>`: stdout или ошибка с текстом stderr.
pub fn networksetup(args: &[&str]) -> Result<String, String> {
    let run = run_with_timeout("/usr/sbin/networksetup", args, COMMAND_TIMEOUT)?;
    if run.ok() {
        Ok(run.stdout)
    } else {
        Err(format!(
            "networksetup {}: {}",
            args.join(" "),
            if run.stderr.trim().is_empty() { run.stdout.trim() } else { run.stderr.trim() }
        ))
    }
}

/// `/bin/launchctl <args>`: успешен ли запуск (код 0).
pub fn launchctl(args: &[&str]) -> bool {
    run_with_timeout("/bin/launchctl", args, COMMAND_TIMEOUT)
        .map(|run| run.ok())
        .unwrap_or(false)
}

/// `/bin/launchctl <args>`: stdout (обрезанный), если код 0.
pub fn launchctl_out(args: &[&str]) -> Option<String> {
    run_with_timeout("/bin/launchctl", args, COMMAND_TIMEOUT)
        .ok()
        .filter(|run| run.ok())
        .map(|run| run.out())
}

/// Идентификатор текущего пользователя (`/usr/bin/id -u`).
pub fn uid() -> String {
    run("/usr/bin/id", &["-u"])
        .map(|run| run.out())
        .unwrap_or_default()
}

/// Экранирует значение для одинарных кавычек в shell: `'\''`.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_escapes_single_quotes() {
        assert_eq!(shell_quote("Wi-Fi"), "'Wi-Fi'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn runs_a_command() {
        let fine = run("/usr/bin/true", &[]).unwrap();
        assert!(fine.ok());
        let failed = run("/usr/bin/false", &[]).unwrap();
        assert!(!failed.ok());
        assert!(run("/usr/bin/definitely-not-here", &[]).is_err());
    }

    #[test]
    fn timeout_returns_an_error_for_a_slow_command() {
        let result = run_with_timeout("/bin/sleep", &["5"], Duration::from_millis(300));
        assert!(result.is_err(), "долгая команда снимается по таймауту");
    }

    #[test]
    fn large_output_does_not_deadlock() {
        let result = run_with_timeout(
            "/bin/sh",
            &["-c", "i=0; while [ $i -lt 4000 ]; do echo 0123456789; i=$((i+1)); done"],
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(result.ok());
        assert_eq!(result.stdout.len(), 4000 * 11);
    }
}
