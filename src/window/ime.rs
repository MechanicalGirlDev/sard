//! Input method (IME) plumbing shared by the window loop and the GUI.
//!
//! A text field asks for the IME with an [`ImeRequest`] in
//! [`FrameOutput::ime`](super::FrameOutput::ime); composition then arrives as
//! [`Event::Ime`].

use super::event::{Event, ImeEvent, Key};

/// A request to let the input method compose into a focused text field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImeRequest {
    /// Top-left corner of the caret, in surface pixels like event positions.
    pub position: (f32, f32),
    /// Size of the caret area the candidate window should not cover.
    pub size: (f32, f32),
    /// Identifies the text being composed into. When it changes, the window drops the
    /// unfinished composition before allowing the IME again.
    pub session: u64,
}

/// Removes input that belongs to the input method rather than to the application.
#[derive(Default)]
pub(crate) struct ImeFilter {
    composing: bool,
}

impl ImeFilter {
    /// Keep what the application should see of one frame's events: no typing or key
    /// press while composing, no editing key in the frame that ends a composition, and
    /// one copy of text reported both as a commit and as a key's text.
    pub(crate) fn frame(&mut self, events: &mut Vec<Event>) {
        let mut ended = false;
        let mut committed: Option<String> = None;
        let mut typed: Option<String> = None;
        events.retain(|event| match event {
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                ended |= self.composing && text.is_empty();
                self.composing = !text.is_empty();
                true
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                ended |= self.composing;
                self.composing = false;
                if typed.take().as_ref() == Some(text) {
                    return false;
                }
                committed = Some(text.clone());
                true
            }
            Event::Ime(ImeEvent::Disabled) | Event::Focused { focused: false } => {
                self.composing = false;
                true
            }
            Event::KeyPress { key, .. } => {
                typed = None;
                !(self.composing || ended && edits(*key))
            }
            Event::Text { text } => {
                if self.composing {
                    false
                } else if committed.as_ref() == Some(text) {
                    committed = None;
                    false
                } else {
                    typed = Some(text.clone());
                    true
                }
            }
            _ => true,
        });
    }

    /// Forget an abandoned composition.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Whether `key` submits, cancels, deletes or moves.
fn edits(key: Key) -> bool {
    matches!(
        key,
        Key::Enter
            | Key::Escape
            | Key::Backspace
            | Key::Delete
            | Key::Tab
            | Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
    )
}

/// A change to make to the OS window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ImeCommand {
    Allow,
    Disallow,
    Area(ImeRequest),
}

/// What turns the window's IME state `previous` into `next`.
pub(crate) fn ime_commands(
    previous: Option<ImeRequest>,
    next: Option<ImeRequest>,
) -> Vec<ImeCommand> {
    let Some(next) = next else {
        return previous.map(|_| ImeCommand::Disallow).into_iter().collect();
    };
    match previous {
        Some(previous) if previous == next => Vec::new(),
        Some(previous) if previous.session == next.session => vec![ImeCommand::Area(next)],
        // Disallowing is what makes the platform drop the unfinished composition.
        Some(_) => vec![
            ImeCommand::Disallow,
            ImeCommand::Allow,
            ImeCommand::Area(next),
        ],
        None => vec![ImeCommand::Allow, ImeCommand::Area(next)],
    }
}

/// The caret area in the window's physical pixels. `surface` differs from `window`
/// only when the swapchain is clamped. X11 takes a single spot and puts the candidate
/// window there, so with `spot_below` the area starts under the caret.
pub(crate) fn window_area(
    request: ImeRequest,
    surface: (u32, u32),
    window: (u32, u32),
    spot_below: bool,
) -> ((f64, f64), (f64, f64)) {
    let x = f64::from(window.0) / f64::from(surface.0.max(1));
    let y = f64::from(window.1) / f64::from(surface.1.max(1));
    let size = (f64::from(request.size.0) * x, f64::from(request.size.1) * y);
    let mut position = (
        f64::from(request.position.0) * x,
        f64::from(request.position.1) * y,
    );
    if spot_below {
        position.1 += size.1;
    }
    (position, size)
}

#[cfg(test)]
mod tests {
    use super::super::event::{ImeEvent, Key, Modifiers};
    use super::*;

    fn key(key: Key) -> Event {
        Event::KeyPress {
            key,
            modifiers: Modifiers::default(),
            handled: false,
        }
    }

    fn text(text: &str) -> Event {
        Event::Text { text: text.into() }
    }

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            cursor: None,
        })
    }

    fn commit(text: &str) -> Event {
        Event::Ime(ImeEvent::Commit(text.into()))
    }

    /// Short names of what survives.
    fn run(filter: &mut ImeFilter, mut events: Vec<Event>) -> Vec<String> {
        filter.frame(&mut events);
        events
            .iter()
            .map(|event| match event {
                Event::KeyPress { key, .. } => format!("{key:?}"),
                Event::Text { text } => format!("text:{text}"),
                Event::Ime(ImeEvent::Commit(text)) => format!("commit:{text}"),
                Event::Ime(ImeEvent::Preedit { text, .. }) => format!("preedit:{text}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    const EDITING: [Key; 10] = [
        Key::Enter,
        Key::Escape,
        Key::Backspace,
        Key::Delete,
        Key::Tab,
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
    ];

    #[test]
    fn the_window_allows_the_ime_only_on_request_and_restarts_per_field() {
        use ImeCommand::{Allow, Area, Disallow};
        let a = ImeRequest {
            position: (10.0, 20.0),
            size: (1.0, 16.0),
            session: 1,
        };
        let moved = ImeRequest {
            position: (30.0, 20.0),
            ..a
        };
        let other = ImeRequest { session: 2, ..a };
        assert_eq!(ime_commands(None, None), []);
        assert_eq!(ime_commands(None, Some(a)), [Allow, Area(a)]);
        assert_eq!(ime_commands(Some(a), Some(a)), []);
        assert_eq!(ime_commands(Some(a), Some(moved)), [Area(moved)]);
        assert_eq!(
            ime_commands(Some(a), Some(other)),
            [Disallow, Allow, Area(other)]
        );
        assert_eq!(ime_commands(Some(a), None), [Disallow]);
    }

    #[test]
    fn the_caret_area_is_in_window_pixels() {
        let request = ImeRequest {
            position: (100.0, 50.0),
            size: (2.0, 20.0),
            session: 0,
        };
        let same = window_area(request, (800, 600), (800, 600), false);
        assert_eq!(same, ((100.0, 50.0), (2.0, 20.0)));
        let clamped = window_area(request, (800, 600), (1600, 1200), false);
        assert_eq!(clamped, ((200.0, 100.0), (4.0, 40.0)));
        let x11 = window_area(request, (800, 600), (800, 600), true);
        assert_eq!(x11.0, (100.0, 70.0));
    }

    #[test]
    fn keys_belong_to_the_ime_while_composing() {
        let mut filter = ImeFilter::default();
        assert_eq!(run(&mut filter, vec![preedit("にほ")]), ["preedit:にほ"]);
        // The composition outlives the frame it started in.
        let mut events: Vec<Event> = EDITING.into_iter().map(key).collect();
        events.extend([key(Key::W), text("w")]);
        assert_eq!(run(&mut filter, events), Vec::<String>::new());
    }

    #[test]
    fn the_key_that_ends_a_composition_is_not_delivered_again() {
        for end in [vec![preedit(""), commit("日本")], vec![commit("日本")]] {
            let mut filter = ImeFilter::default();
            drop(run(&mut filter, vec![preedit("にほん")]));
            let mut events = end;
            events.extend([key(Key::Enter), key(Key::Escape), key(Key::Backspace)]);
            let kept = run(&mut filter, events);
            let keys: Vec<_> = kept.iter().filter(|e| !e.contains(':')).collect();
            assert_eq!(keys, Vec::<&String>::new());
            // A later press is the user's own.
            assert_eq!(run(&mut filter, vec![key(Key::Enter)]), ["Enter"]);
        }
    }

    #[test]
    fn a_key_before_any_composition_is_kept() {
        let mut filter = ImeFilter::default();
        let kept = run(&mut filter, vec![key(Key::Enter), key(Key::A), text("a")]);
        assert_eq!(kept, ["Enter", "A", "text:a"]);
    }

    #[test]
    fn the_same_characters_are_not_delivered_twice() {
        let mut filter = ImeFilter::default();
        let kept = run(&mut filter, vec![commit("あ"), key(Key::A), text("あ")]);
        assert_eq!(kept, ["commit:あ", "A"]);
        let kept = run(&mut filter, vec![key(Key::A), text("い"), commit("い")]);
        assert_eq!(kept, ["A", "text:い"]);
        // Two keystrokes that happen to match are two characters.
        let kept = run(
            &mut filter,
            vec![key(Key::A), text("a"), key(Key::A), text("a")],
        );
        assert_eq!(kept, ["A", "text:a", "A", "text:a"]);
        let kept = run(&mut filter, vec![commit("う"), commit("う")]);
        assert_eq!(kept, ["commit:う", "commit:う"]);
    }

    #[test]
    fn disabling_or_losing_the_window_ends_the_composition() {
        for end in [
            Event::Ime(ImeEvent::Disabled),
            Event::Focused { focused: false },
        ] {
            let mut filter = ImeFilter::default();
            drop(run(&mut filter, vec![preedit("に")]));
            drop(run(&mut filter, vec![end]));
            assert_eq!(run(&mut filter, vec![key(Key::Enter)]), ["Enter"]);
        }
    }
}
