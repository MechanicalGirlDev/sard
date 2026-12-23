//! Input method (IME) plumbing shared by the window loop and the GUI.
//!
//! A text field asks for the IME with an [`ImeRequest`] in
//! [`FrameOutput::ime`](super::FrameOutput::ime); composition then arrives as
//! [`Event::Ime`].

use winit::raw_window_handle::RawWindowHandle;

use super::event::{Event, ImeEvent, Key, Modifiers};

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
    /// press while composing, and no editing key in the frame that ends a composition.
    ///
    /// Without `allowed` (no text field asked for the IME) nothing is composing and no
    /// key is removed, whatever the platform still reports. Filtering twice removes
    /// nothing more, as the window and the GUI both do.
    pub(crate) fn frame(&mut self, events: &mut Vec<Event>, allowed: bool) {
        strip_control_commits(events);
        if !allowed {
            self.composing = false;
            return;
        }
        let mut ended = false;
        events.retain(|event| match event {
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                ended |= self.composing && text.is_empty();
                self.composing = !text.is_empty();
                true
            }
            Event::Ime(ImeEvent::Commit(_)) => {
                ended |= self.composing;
                self.composing = false;
                true
            }
            Event::Ime(ImeEvent::Disabled) | Event::Focused { focused: false } => {
                self.composing = false;
                true
            }
            Event::KeyPress { key, .. } => !(self.composing || ended && edits(*key)),
            Event::Text { .. } => !self.composing,
            _ => true,
        });
    }

    /// Forget an abandoned composition.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Keep one copy of text reported both as a commit and as a key's text. Unlike the
/// filter this must see a frame's events only once: a second pass would take a real
/// keystroke for the echo.
pub(crate) fn drop_echoes(events: &mut Vec<Event>) {
    let mut committed: Option<String> = None;
    let mut typed: Option<String> = None;
    events.retain(|event| match event {
        Event::Ime(ImeEvent::Commit(text)) => {
            if typed.take().as_ref() == Some(text) {
                return false;
            }
            committed = Some(text.clone());
            true
        }
        Event::KeyPress { .. } => {
            typed = None;
            true
        }
        Event::Text { text } => {
            if committed.as_ref() == Some(text) {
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

/// Keep control characters out of commits. An input method that dies while composing
/// makes XIM hand the next key back as a commit: Escape is delivered as the key it was,
/// and anything else is dropped, so that no submit or delete is ever made up.
fn strip_control_commits(events: &mut Vec<Event>) {
    let dirty = |event: &Event| matches!(event, Event::Ime(ImeEvent::Commit(text)) if text.chars().any(char::is_control));
    if !events.iter().any(dirty) {
        return;
    }
    let escape =
        |event: &Event| matches!(event, Event::Ime(ImeEvent::Commit(text)) if text == "\u{1b}");
    let empty = |event: &Event| matches!(event, Event::Ime(ImeEvent::Preedit { text, .. }) if text.is_empty());
    // winit ends the composition just before such a commit. That must not count as a
    // composition ended by a key, or the restored Escape would be taken for that key.
    let mut i = 1;
    while i < events.len() {
        if escape(&events[i]) && empty(&events[i - 1]) {
            drop(events.remove(i - 1));
        } else {
            i += 1;
        }
    }
    *events = core::mem::take(events)
        .into_iter()
        .flat_map(|event| match event {
            Event::Ime(ImeEvent::Commit(text)) if text == "\u{1b}" => [
                Some(Event::Ime(ImeEvent::Disabled)),
                Some(Event::KeyPress {
                    key: Key::Escape,
                    modifiers: Modifiers::default(),
                    handled: false,
                }),
            ],
            Event::Ime(ImeEvent::Commit(text)) if text.chars().any(char::is_control) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                let kept = if text.is_empty() {
                    ImeEvent::Preedit { text, cursor: None }
                } else {
                    ImeEvent::Commit(text)
                };
                [Some(Event::Ime(kept)), None]
            }
            other => [Some(other), None],
        })
        .flatten()
        .collect();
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

/// The window loop's side of the IME: the request in force and the input filter.
#[derive(Default)]
pub(crate) struct WindowIme {
    request: Option<ImeRequest>,
    filter: ImeFilter,
}

impl WindowIme {
    /// Take the pending events as the frame callback should see them.
    pub(crate) fn take_events(&mut self, pending: &mut Vec<Event>) -> Vec<Event> {
        let mut events = core::mem::take(pending);
        self.filter.frame(&mut events, self.request.is_some());
        events
    }

    /// Put the frame's request in force and return what to tell the OS window.
    pub(crate) fn update(&mut self, next: Option<ImeRequest>) -> Vec<ImeCommand> {
        let commands = ime_commands(self.request, next);
        self.request = next;
        // Either way the OS window starts from no composition.
        if commands
            .iter()
            .any(|c| matches!(c, ImeCommand::Allow | ImeCommand::Disallow))
        {
            self.filter.reset();
        }
        commands
    }
}

/// The platform's IME event as sard's.
pub(crate) fn platform_event(ime: winit::event::Ime) -> Event {
    use winit::event::Ime;
    Event::Ime(match ime {
        Ime::Enabled => ImeEvent::Enabled,
        Ime::Preedit(text, cursor) => ImeEvent::Preedit { text, cursor },
        Ime::Commit(text) => ImeEvent::Commit(text),
        Ime::Disabled => ImeEvent::Disabled,
    })
}

/// Whether the platform places the candidate window at a single spot, as XIM does,
/// instead of keeping clear of an area.
pub(crate) fn takes_single_spot(handle: RawWindowHandle) -> bool {
    matches!(handle, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_))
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
        filter.frame(&mut events, true);
        names(&events)
    }

    fn names(events: &[Event]) -> Vec<String> {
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

    const EDITING: [Key; 13] = [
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
        Key::End,
        Key::PageUp,
        Key::PageDown,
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
        let echoes = |mut events: Vec<Event>| {
            drop_echoes(&mut events);
            names(&events)
        };
        let kept = echoes(vec![commit("あ"), key(Key::A), text("あ")]);
        assert_eq!(kept, ["commit:あ", "A"]);
        let kept = echoes(vec![key(Key::A), text("い"), commit("い")]);
        assert_eq!(kept, ["A", "text:い"]);
        // Two keystrokes that happen to match are two characters.
        let kept = echoes(vec![key(Key::A), text("a"), key(Key::A), text("a")]);
        assert_eq!(kept, ["A", "text:a", "A", "text:a"]);
        let kept = echoes(vec![commit("う"), commit("う")]);
        assert_eq!(kept, ["commit:う", "commit:う"]);
        // One commit has one echo, and one typed text absorbs one commit.
        let kept = echoes(vec![commit("a"), text("a"), key(Key::A), text("a")]);
        assert_eq!(kept, ["commit:a", "A", "text:a"]);
        let kept = echoes(vec![text("a"), commit("a"), commit("a")]);
        assert_eq!(kept, ["text:a", "commit:a"]);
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

    fn request(session: u64) -> ImeRequest {
        ImeRequest {
            position: (0.0, 0.0),
            size: (1.0, 16.0),
            session,
        }
    }

    fn take(window: &mut WindowIme, mut events: Vec<Event>) -> Vec<String> {
        names(&window.take_events(&mut events))
    }

    #[test]
    fn a_composition_reported_while_disallowed_swallows_nothing() {
        let after = || vec![key(Key::Escape), key(Key::Enter), key(Key::S)];
        // Never allowed.
        let mut window = WindowIme::default();
        drop(take(&mut window, vec![preedit("に")]));
        assert_eq!(take(&mut window, after()), ["Escape", "Enter", "S"]);
        // A late event after disallowing, even in the same frame as the keys.
        drop(window.update(Some(request(1))));
        drop(window.update(None));
        let mut events = vec![preedit("に")];
        events.extend(after());
        assert_eq!(
            take(&mut window, events),
            ["preedit:に", "Escape", "Enter", "S"]
        );
        // Nor does it survive into the next allowance.
        drop(window.update(Some(request(2))));
        assert_eq!(take(&mut window, after()), ["Escape", "Enter", "S"]);
    }

    #[test]
    fn the_window_filters_while_allowed_and_restarts_clean() {
        use ImeCommand::{Allow, Area, Disallow};
        let mut window = WindowIme::default();
        assert_eq!(window.update(Some(request(1))), [Allow, Area(request(1))]);
        assert_eq!(window.update(Some(request(1))), [], "not remembered");
        let mut pending = vec![preedit("に"), key(Key::Enter)];
        assert_eq!(names(&window.take_events(&mut pending)), ["preedit:に"]);
        assert_eq!(pending.len(), 0, "events must be taken once");
        assert_eq!(take(&mut window, vec![key(Key::Enter)]).len(), 0);
        // Restarting for another field drops the composition.
        assert_eq!(
            window.update(Some(request(2))),
            [Disallow, Allow, Area(request(2))]
        );
        assert_eq!(take(&mut window, vec![key(Key::Enter)]), ["Enter"]);
    }

    /// Random requests and events: a frame without a request loses no key press.
    #[test]
    fn without_a_request_every_key_press_arrives() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut window = WindowIme::default();
        let mut requested = false;
        for step in 0..20_000 {
            if below(4) == 0 {
                let next = (below(2) == 0).then(|| request(below(3)));
                requested = next.is_some();
                drop(window.update(next));
                continue;
            }
            let mut events = Vec::new();
            let mut pressed = Vec::new();
            for _ in 0..below(6) {
                events.push(match below(9) {
                    0 => preedit("に"),
                    1 => preedit(""),
                    2 => commit("日"),
                    3 => commit("\u{1b}"),
                    4 => text("日"),
                    5 => Event::Ime(ImeEvent::Enabled),
                    6 => Event::Ime(ImeEvent::Disabled),
                    7 => Event::Focused {
                        focused: below(2) == 0,
                    },
                    _ => {
                        let at = usize::try_from(below(13)).unwrap_or(0);
                        let sent = if below(4) == 0 { Key::S } else { EDITING[at] };
                        pressed.push(format!("{sent:?}"));
                        key(sent)
                    }
                });
            }
            let kept = take(&mut window, events);
            if !requested {
                let mut kept = kept.iter();
                for name in &pressed {
                    assert!(kept.any(|k| k == name), "step {step}: lost {name}");
                }
            }
        }
    }

    #[test]
    fn every_editing_key_stays_with_the_ime_in_the_frame_that_ends_a_composition() {
        for editing in EDITING {
            let mut filter = ImeFilter::default();
            drop(run(&mut filter, vec![preedit("に")]));
            let kept = run(&mut filter, vec![commit("に"), key(editing), key(Key::A)]);
            assert_eq!(kept, ["commit:に", "A"], "{editing:?}");
        }
    }

    #[test]
    fn control_characters_are_never_committed() {
        // An input method that dies mid-composition: XIM hands Escape back as text.
        for allowed in [true, false] {
            let mut filter = ImeFilter::default();
            let mut events = vec![preedit("に")];
            filter.frame(&mut events, allowed);
            let mut events = vec![commit("\u{1b}")];
            filter.frame(&mut events, allowed);
            assert_eq!(names(&events), ["Ime(Disabled)", "Escape"], "{allowed}");
        }
        // winit ends the composition first, in the same frame.
        let mut filter = ImeFilter::default();
        drop(run(&mut filter, vec![preedit("に")]));
        let mut events = vec![preedit(""), commit("\u{1b}")];
        filter.frame(&mut events, true);
        // The GUI filters the same frame again.
        ImeFilter::default().frame(&mut events, true);
        assert_eq!(names(&events), ["Ime(Disabled)", "Escape"]);
        // Other control characters are dropped, never turned into keys.
        let mut filter = ImeFilter::default();
        for control in ["\r", "\t", "\u{8}", "\u{7f}"] {
            drop(run(&mut filter, vec![preedit("に")]));
            assert_eq!(run(&mut filter, vec![commit(control)]), ["preedit:"]);
            assert_eq!(run(&mut filter, vec![key(Key::Enter)]), ["Enter"]);
        }
        assert_eq!(run(&mut filter, vec![commit("a\u{1b}b")]), ["commit:ab"]);
        // An empty commit is left alone.
        assert_eq!(run(&mut filter, vec![commit("")]), ["commit:"]);
    }

    #[test]
    fn platform_events_keep_their_meaning() {
        use winit::event::Ime;
        let all = [
            Ime::Enabled,
            Ime::Preedit("に".into(), Some((0, 3))),
            Ime::Commit("日".into()),
            Ime::Disabled,
        ];
        let got: Vec<String> = all
            .into_iter()
            .map(|ime| format!("{:?}", platform_event(ime)))
            .collect();
        let want = [
            ImeEvent::Enabled,
            ImeEvent::Preedit {
                text: "に".into(),
                cursor: Some((0, 3)),
            },
            ImeEvent::Commit("日".into()),
            ImeEvent::Disabled,
        ]
        .map(|ime| format!("{:?}", Event::Ime(ime)));
        assert_eq!(got, want);
    }

    #[test]
    fn only_x11_takes_a_single_spot() {
        use winit::raw_window_handle::{
            WaylandWindowHandle, Win32WindowHandle, XcbWindowHandle, XlibWindowHandle,
        };
        let one = core::num::NonZeroU32::MIN;
        let xlib = RawWindowHandle::Xlib(XlibWindowHandle::new(1));
        let xcb = RawWindowHandle::Xcb(XcbWindowHandle::new(one));
        assert!(takes_single_spot(xlib) && takes_single_spot(xcb));
        let wayland =
            RawWindowHandle::Wayland(WaylandWindowHandle::new(core::ptr::NonNull::dangling()));
        let win32 = RawWindowHandle::Win32(Win32WindowHandle::new(core::num::NonZeroIsize::MIN));
        assert!(!takes_single_spot(wayland) && !takes_single_spot(win32));
    }
}
