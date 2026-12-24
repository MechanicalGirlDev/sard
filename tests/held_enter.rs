//! A held Enter is one press, seen through a real window. winit's `KeyEvent` cannot be
//! built in a test, so this drives the window loop with `xdotool`. It needs an X server:
//! `SARD_X11_TEST=1 xvfb-run cargo test --test held_enter`. Without the variable it does
//! nothing.

use std::{
    io::Write,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use sard::window::{Event, FrameOutput, Key, Window, WindowSettings};

const TITLE: &str = "sard held enter";

fn xdotool(args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("xdotool").args(args).status()?;
    anyhow::ensure!(status.success(), "xdotool {args:?}: {status}");
    Ok(())
}

/// Hold each key long enough for the server to repeat it.
fn hold_keys() -> anyhow::Result<()> {
    xdotool(&["search", "--sync", "--name", TITLE, "windowfocus", "--sync"])?;
    thread::sleep(Duration::from_millis(500));
    for key in ["BackSpace", "Return"] {
        xdotool(&["keydown", key])?;
        thread::sleep(Duration::from_millis(1500));
        xdotool(&["keyup", key])?;
        thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    if std::env::var_os("SARD_X11_TEST").is_none() {
        writeln!(
            std::io::stdout(),
            "held_enter: skipped, set SARD_X11_TEST=1 under an X server"
        )?;
        return Ok(());
    }
    let done = Arc::new(AtomicBool::new(false));
    let keys = {
        let done = Arc::clone(&done);
        thread::spawn(move || {
            let result = hold_keys();
            done.store(true, Ordering::SeqCst);
            result
        })
    };
    // Backspace shows that the server repeats held keys at all.
    let presses = Arc::new(std::sync::Mutex::new((0, 0)));
    let seen = Arc::clone(&presses);
    let start = Instant::now();
    Window::new(WindowSettings {
        title: TITLE.into(),
        ..WindowSettings::default()
    })?
    .render_loop((), move |(), input| {
        if let Ok(mut seen) = seen.lock() {
            for event in &input.events {
                match event {
                    Event::KeyPress {
                        key: Key::Backspace,
                        ..
                    } => seen.0 += 1,
                    Event::KeyPress {
                        key: Key::Enter, ..
                    } => seen.1 += 1,
                    _ => {}
                }
            }
        }
        FrameOutput {
            exit: done.load(Ordering::SeqCst) || start.elapsed() > Duration::from_secs(30),
            ..FrameOutput::default()
        }
    })?;
    keys.join()
        .map_err(|_| anyhow::anyhow!("key thread panicked"))??;
    let (backspace, enter) = *presses
        .lock()
        .map_err(|_| anyhow::anyhow!("key count poisoned"))?;
    writeln!(
        std::io::stdout(),
        "held_enter: Backspace {backspace} presses, Enter {enter}"
    )?;
    anyhow::ensure!(backspace > 1, "the server repeated no key");
    anyhow::ensure!(enter == 1, "a held Enter made {enter} presses");
    Ok(())
}
