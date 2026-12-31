//! `codync-host tui`: the Codync client for a terminal. It talks to a host over the
//! same HTTP + SSE API as the phone and desktop apps (locally: no pairing needed).

mod app;
mod appearance;
mod choice;
mod connections;
mod details;
mod drafts;
mod l10n;
mod manage;
mod md;
pub(crate) mod net;
mod routine_runs;
mod sheets;
#[cfg(test)]
mod story;
mod view;

use anyhow::{Context, Result};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange,
    EnableMouseCapture, Event, EventStream, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io::Write as _;
use std::time::Duration;

/// Puts the terminal back however we leave (including a panic).
struct Restore {
    enhanced: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        restore(self.enhanced);
    }
}

fn restore(enhanced: bool) {
    let mut out = std::io::stdout();
    if enhanced {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(out, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

/// Whether the user of this terminal sees the computer's own browser: not over SSH, nor on a Linux console without a
/// desktop. `set` tells whether an environment variable is.
fn has_browser(os: &str, set: impl Fn(&str) -> bool) -> bool {
    !["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"].into_iter().any(&set)
        && (os != "linux" || set("DISPLAY") || set("WAYLAND_DISPLAY"))
}

/// `url`: the host to attach to, when not this computer's on `port`.
pub async fn run(url: Option<String>, port: u16, token: Option<String>) -> Result<()> {
    let on_this_computer = url.is_none();
    // A token of its own is another computer's, whose port is forwarded here.
    let browser_sign_in = on_this_computer
        && token.is_none()
        && has_browser(std::env::consts::OS, |name| std::env::var_os(name).is_some());
    let url = url.unwrap_or_else(|| format!("http://127.0.0.1:{port}"));
    let client = net::Client::new(&url, token.as_deref());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = app::App::new(client.clone(), tx.clone(), url);
    app.on_this_computer = on_this_computer;
    app.browser_sign_in = browser_sign_in;
    app.port = port;
    app.open_whats_new();
    app.open_kofi();
    let mut drafts = match drafts::Drafts::load(&app.url).await {
        Ok(saved) => {
            app.drafts = saved.restore();
            app.files = saved.restore_files();
            app.draft_files_lost(saved.missing_files);
            Some(saved)
        }
        Err(error) => {
            app.flash(&l10n::tr(&l10n::fill("Couldn't restore drafts: {error}", &[("error", &error.to_string())])));
            None
        }
    };

    // interface-text-ok: the command says it, in English as everything it prints
    terminal::enable_raw_mode().context("this needs an interactive terminal")?;
    let mut out = std::io::stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste, EnableFocusChange)?;
    // Lets terminals that support it report shift+enter apart from enter.
    let enhanced = terminal::supports_keyboard_enhancement().unwrap_or(false)
        && execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)).is_ok();
    let _restore = Restore { enhanced };
    let hook = std::panic::take_hook();
    let reporter = client.clone();
    std::panic::set_hook(Box::new(move |info| {
        restore(enhanced);
        reporter.report_panic(info);
        hook(info);
    }));
    let mut term = Terminal::new(CrosstermBackend::new(out))?;

    app.call("hello", serde_json::json!({}), app::After::Hello);
    client.spawn_stream(tx);
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    // A setup terminal has the real screen (not the alternate one) while it runs.
    let mut in_shell = false;
    loop {
        if app.shell.is_some() != in_shell {
            in_shell = !in_shell;
            let out = term.backend_mut();
            if in_shell {
                execute!(out, DisableMouseCapture, LeaveAlternateScreen)?;
                let keys = l10n::tr("Press ^] to close the terminal and go back to Codync.");
                write!(out, "\x1b[2J\x1b[H\x1b[2m{keys}\x1b[0m\r\n")?;
            } else {
                execute!(out, EnterAlternateScreen, EnableMouseCapture)?;
                term.clear()?;
            }
        }
        if let Some(sh) = app.shell.as_mut().filter(|s| !s.out.is_empty()) {
            let out = term.backend_mut();
            out.write_all(&std::mem::take(&mut sh.out))?;
            out.flush()?;
        }
        if dirty && !in_shell {
            app.tick();
            app.report_screen();
            app.kofi_seen();
            app.whats_new_seen();
            term.draw(|f| view::draw(f, &mut app))?;
            dirty = false;
        }
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(Event::Key(k))) if k.kind != KeyEventKind::Release => app.on_key(k),
                Some(Ok(Event::Paste(s))) => app.on_paste(&s),
                Some(Ok(Event::Mouse(m))) => app.on_mouse(m),
                Some(Ok(Event::FocusGained)) => app.term_focused = true,
                Some(Ok(Event::FocusLost)) => app.term_focused = false,
                Some(Ok(Event::Resize(cols, rows))) => app.on_resize(cols, rows),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break,
            },
            Some(msg) = rx.recv() => {
                app.on_msg(msg);
                // Apply a burst (catch-up) before drawing once.
                while let Ok(msg) = rx.try_recv() {
                    app.on_msg(msg);
                }
            }
            _ = tick.tick() => {
                if !in_shell {
                    app.refresh_workflow_activity(std::time::Instant::now());
                }
                if !app.animating() {
                    continue;
                }
                app.frame += 1;
            }
        }
        dirty = true;
        if let Some(saved) = drafts.as_mut()
            && let Err(error) = saved.save(&app.drafts, &app.files).await
        {
            app.flash(&format!("{} {error}", l10n::tr("Couldn't save this draft. Keep the app open and retry.")));
        }
        if app.quit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_terminal_over_ssh_or_without_a_desktop_has_no_browser_to_sign_in_with() {
        let browser = |os: &str, env: &[&str]| super::has_browser(os, |name| env.contains(&name));
        assert!(browser("macos", &[]) && browser("windows", &[]));
        assert!(browser("linux", &["DISPLAY"]) && browser("linux", &["WAYLAND_DISPLAY"]));
        assert!(!browser("linux", &[]), "a console");
        for ssh in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
            assert!(!browser("macos", &[ssh]) && !browser("linux", &["DISPLAY", ssh]), "{ssh}");
        }
    }
}
