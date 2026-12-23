//! Following a check or a strategy search while the service runs it: the
//! animated crystal with the stage, progress and the latest checks.
use crate::art;
use crate::term::{Role, Theme, truncate};
use crate::view::service_name;
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::time::{Duration, Instant};
use zapret_core::{DaemonCommand, Snapshot, ipc};

/// Longest run: a search is capped at three minutes plus the final checks.
const LIMIT: Duration = Duration::from_secs(300);
const FRAME: Duration = Duration::from_millis(80);
const POLL: Duration = Duration::from_millis(320);
const ROWS: usize = 9;
/// Narrower terminals get a one-line spinner instead of the logo.
const WIDE: usize = 60;

pub struct Follow<'a> {
    pub theme: &'a Theme,
    pub columns: usize,
    pub title: &'a str,
    /// Ctrl+C cancels the operation (the user started it) instead of only
    /// leaving it running in the service.
    pub cancel: bool,
}

/// How following ended.
pub enum Outcome {
    Done(Box<Snapshot>),
    /// The user cancelled it; the service restored the previous setting.
    Cancelled,
    /// Ctrl+C while only watching: the service carries on.
    Left,
}

async fn snapshot() -> Result<Snapshot> {
    ipc::request_command(DaemonCommand::Snapshot).await
}

/// Restores the cursor even if following ends with an error.
struct Cursor(bool);

impl Cursor {
    fn hide(animated: bool) -> Self {
        if animated {
            print!("\x1b[?25l");
            let _ = std::io::stdout().flush();
        }
        Self(animated)
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        if self.0 {
            print!("\x1b[?25h");
            let _ = std::io::stdout().flush();
        }
    }
}

fn crystal(theme: &Theme, rows: usize, seconds: f32) -> Vec<String> {
    art::logo(theme, rows, Some(seconds * 0.55))
}

/// Show the real progress animation without connecting to the daemon.
pub async fn preview(theme: &Theme) -> Result<()> {
    let (width, height) = crate::term::size();
    let rows = ROWS.min(height.saturating_sub(1)).min(width / 2).max(1);
    if !theme.tty || theme.depth == crate::term::Depth::None {
        for line in art::logo(theme, rows, None) {
            let _ = writeln!(std::io::stdout().lock(), "{line}");
        }
        return Ok(());
    }

    // Leave the cursor on the blank line below the frame. This local command
    // has no operation to cancel, so the terminal can handle Ctrl+C directly.
    let mut ticker = tokio::time::interval(FRAME);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let started = Instant::now();
    let mut drawn = 0;
    loop {
        ticker.tick().await;
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_secs(6) {
            break;
        }
        Follow::draw(&crystal(theme, rows, elapsed.as_secs_f32()), drawn);
        drawn = rows;
    }
    Follow::draw(&art::logo(theme, rows, None), drawn);
    Ok(())
}

impl Follow<'_> {
    pub async fn run(&self) -> Result<Outcome> {
        let animated = self.theme.tty && self.theme.depth != crate::term::Depth::None;
        let _cursor = Cursor::hide(animated);
        let started = Instant::now();
        let mut state = snapshot().await?;
        let mut polled = Instant::now();
        let mut drawn = 0;
        let mut cancelling = false;
        let mut last_stage = String::new();
        let mut interrupt = Box::pin(tokio::signal::ctrl_c());
        let mut ticker = tokio::time::interval(FRAME);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if !state.operation.busy {
                self.clear(drawn);
                return Ok(if cancelling {
                    Outcome::Cancelled
                } else {
                    Outcome::Done(Box::new(state))
                });
            }
            if started.elapsed() > LIMIT {
                self.clear(drawn);
                bail!("Истекло время ожидания. Проверьте состояние: iolitctl status");
            }
            if animated {
                let frame = self.frame(&state, started.elapsed(), cancelling);
                Self::draw(&frame, drawn);
                drawn = frame.len();
            } else if state.operation.stage != last_stage {
                last_stage.clone_from(&state.operation.stage);
                let line = self.progress_line(&state, started.elapsed());
                let _ = writeln!(std::io::stdout().lock(), "{line}");
            }
            tokio::select! {
                _ = ticker.tick() => {}
                signal = &mut interrupt => {
                    signal.context("Не удалось обработать Ctrl+C")?;
                    if !self.cancel || cancelling {
                        self.clear(drawn);
                        return Ok(Outcome::Left);
                    }
                    cancelling = true;
                    interrupt = Box::pin(tokio::signal::ctrl_c());
                    let _: serde_json::Value =
                        ipc::request_command(DaemonCommand::CancelOperation).await?;
                }
            }
            if polled.elapsed() >= POLL {
                state = snapshot().await?;
                polled = Instant::now();
            }
        }
    }

    fn draw(frame: &[String], drawn: usize) {
        let mut out = String::new();
        if drawn > 0 {
            out.push_str(&format!("\x1b[{drawn}F"));
        }
        for line in frame {
            out.push_str("\x1b[2K");
            out.push_str(line);
            out.push('\n');
        }
        print!("{out}");
        let _ = std::io::stdout().flush();
    }

    fn clear(&self, drawn: usize) {
        if drawn > 0 {
            print!("\x1b[{drawn}F\x1b[J");
            let _ = std::io::stdout().flush();
        }
    }

    pub fn frame(&self, state: &Snapshot, elapsed: Duration, cancelling: bool) -> Vec<String> {
        let t = self.theme;
        let seconds = elapsed.as_secs_f32();
        if self.columns < WIDE {
            const SPIN: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
            let spin = SPIN[(seconds * 12.0) as usize % SPIN.len()];
            let text = truncate(
                &format!("{} · {}", self.title, state.operation.stage),
                self.columns.saturating_sub(4),
            );
            return vec![format!(
                "  {} {}",
                t.bold(Role::Accent, &spin.to_string()),
                t.paint(Role::Text, &text)
            )];
        }
        let logo = crystal(t, ROWS, seconds);
        let room = self
            .columns
            .saturating_sub(2 + art::columns(ROWS) + 4)
            .max(10);
        let op = &state.operation;
        let fit = |text: &str| truncate(text, room);
        let mut right = vec![
            String::new(),
            t.bold(Role::Accent, &fit(&format!("◆ {}", self.title))),
            // The first stage often repeats the title.
            if op.stage == self.title {
                String::new()
            } else {
                t.paint(Role::Text, &fit(&op.stage))
            },
            String::new(),
            self.bar(state, seconds, room),
            String::new(),
            self.checks(state, room),
            String::new(),
        ];
        right.push(if cancelling {
            t.paint(
                Role::Warn,
                &fit("Отменяем, служба вернёт прежнюю настройку…"),
            )
        } else if self.cancel {
            t.paint(Role::Dim, &fit("Ctrl+C — отменить"))
        } else {
            t.paint(
                Role::Dim,
                &fit("Ctrl+C — перестать следить, служба продолжит"),
            )
        });
        logo.into_iter()
            .zip(right)
            .map(|(art, text)| format!("  {art}    {text}"))
            .collect()
    }

    /// Progress over the strategies, or a sweeping light while it is unknown.
    fn bar(&self, state: &Snapshot, seconds: f32, room: usize) -> String {
        let t = self.theme;
        let op = &state.operation;
        let clock = format!("{}:{:02}", seconds as u64 / 60, seconds as u64 % 60);
        let length = room.saturating_sub(18).clamp(8, 28);
        let (filled, count) = if op.total > 0 {
            let done = op.current.min(op.total);
            (
                (done * length).div_ceil(op.total),
                format!("  {done} из {}", op.total),
            )
        } else {
            (0, String::new())
        };
        let mut bar = String::new();
        if op.total > 0 {
            bar += &t.paint(Role::Accent, &"━".repeat(filled));
            bar += &t.paint(Role::Dim, &"─".repeat(length - filled));
        } else {
            let head = (seconds * 10.0) as usize % (length + 6);
            for i in 0..length {
                let near = head.abs_diff(i + 3);
                bar += &match near {
                    0 => t.bold(Role::Accent, "━"),
                    1 | 2 => t.paint(Role::Label, "━"),
                    _ => t.paint(Role::Dim, "─"),
                };
            }
        }
        format!(
            "{bar}{}{}",
            t.paint(Role::Text, &count),
            t.paint(Role::Dim, &format!("  {clock}"))
        )
    }

    /// The latest round of checks as a row of marks.
    fn checks(&self, state: &Snapshot, room: usize) -> String {
        let t = self.theme;
        let mut used = 0;
        let mut out = String::new();
        for check in &state.operation.results {
            let name = service_name(&check.id);
            let width = name.chars().count() + 4;
            if used + width > room {
                break;
            }
            used += width;
            let mark = if check.ok {
                t.bold(Role::Ok, "✓")
            } else {
                t.bold(Role::Bad, "✗")
            };
            out += &format!("{mark} {}  ", t.paint(Role::Text, name));
        }
        if out.is_empty() {
            t.paint(Role::Dim, &truncate("Готовим проверки…", room))
        } else {
            out.trim_end().to_owned()
        }
    }

    /// One line per stage, for logs and pipes.
    fn progress_line(&self, state: &Snapshot, elapsed: Duration) -> String {
        let op = &state.operation;
        let step = if op.total > 0 {
            format!(" [{}/{}]", op.current.min(op.total), op.total)
        } else {
            String::new()
        };
        format!(
            "{}:{:02}{step} {}",
            elapsed.as_secs() / 60,
            elapsed.as_secs() % 60,
            op.stage
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::{Depth, width};
    use serde_json::json;

    #[test]
    fn frames_fit_the_terminal() {
        let state: Snapshot = serde_json::from_value(json!({
            "version": "1",
            "service": {
                "installed": true, "running": true, "platform": "linux", "engine": "nfqws2",
                "strategy": "x", "uptime_secs": 0,
                "capabilities": {"tcp": true, "udp": true, "ipv6": false, "packet_injection": true},
                "warnings": [], "packets": 0, "modified_packets": 0, "errors": 0
            },
            "strategies": [],
            "operation": {
                "busy": true, "stage": "Проверяем очень длинное название стратегии ALT 9",
                "current": 7, "total": 19,
                "results": [
                    {"id": "internet", "name": "Интернет", "protocol": "TCP", "ok": true, "latency_ms": 40, "detail": ""},
                    {"id": "youtube", "name": "YouTube", "protocol": "TLS", "ok": false, "latency_ms": 0, "detail": ""}
                ]
            }
        }))
        .unwrap();
        for depth in [Depth::Full, Depth::Ansi256, Depth::Ansi16] {
            let theme = Theme {
                depth,
                light: false,
                tty: true,
            };
            for columns in [40, 64, 120] {
                let follow = Follow {
                    theme: &theme,
                    columns,
                    title: "Подбираем стратегию",
                    cancel: true,
                };
                for second in 0..6 {
                    let frame = follow.frame(&state, Duration::from_millis(second * 700), false);
                    assert!(frame.iter().all(|line| width(line) <= columns), "{columns}");
                    assert_eq!(frame.len(), if columns < WIDE { 1 } else { ROWS });
                }
            }
        }
    }
}
