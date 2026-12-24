//! Input that was waiting for a field must never act on it later.

use glam::Vec2;

use super::{Gui, Id, NumberCommit, Range, TextResponse};
use crate::{
    window::event::{Event, Key, Modifiers, MouseButton},
    WgpuContext,
};

fn key(key: Key) -> Event {
    Event::KeyPress {
        key,
        modifiers: Modifiers::default(),
        handled: false,
    }
}

fn typed(text: &str) -> Event {
    Event::Text { text: text.into() }
}

fn press(at: Vec2) -> Event {
    Event::MousePress {
        button: MouseButton::Left,
        position: at.into(),
        modifiers: Modifiers::default(),
        handled: false,
    }
}

fn release(at: Vec2) -> Event {
    Event::MouseRelease {
        button: MouseButton::Left,
        position: at.into(),
        modifiers: Modifiers::default(),
        handled: false,
    }
}

const ENTER_ONLY: NumberCommit = NumberCommit {
    on_tab: false,
    on_blur: false,
};

/// Number fields, one below another, then a text field.
struct Form {
    gui: Gui,
    commits: Vec<NumberCommit>,
    values: Vec<f32>,
    text: String,
    enabled: Vec<bool>,
    hidden: Vec<bool>,
    /// Each field's response id while it is not being typed into.
    ids: Vec<Id>,
}

impl Form {
    fn new(ctx: &WgpuContext, commits: &[NumberCommit]) -> Self {
        let mut form = Self {
            gui: Gui::new(ctx, wgpu::TextureFormat::Rgba8Unorm),
            commits: commits.to_vec(),
            values: commits.iter().map(|_| 1.0).collect(),
            text: String::new(),
            enabled: vec![true; commits.len() + 1],
            hidden: vec![false; commits.len() + 1],
            ids: Vec::new(),
        };
        form.ids = form
            .frame(&[])
            .iter()
            .flatten()
            .map(|r| r.response.id)
            .collect();
        form
    }

    /// The responses by field; `None` for one that is not drawn. The text field is last.
    fn frame(&mut self, events: &[Event]) -> Vec<Option<TextResponse>> {
        self.gui.begin_frame(events, 400, 300, 0.016);
        let mut ui = self.gui.root();
        let mut out = Vec::new();
        for (i, (value, commit)) in self.values.iter_mut().zip(&self.commits).enumerate() {
            if self.hidden[i] {
                let _ = ui.allocate_row(22.0);
                out.push(None);
                continue;
            }
            ui.set_enabled(self.enabled[i]);
            ui.set_next_id(("number", i));
            out.push(Some(ui.drag_value_edit_with(
                value,
                0.1,
                Range::new(-100.0, 100.0),
                1,
                *commit,
            )));
        }
        let last = self.values.len();
        if self.hidden[last] {
            out.push(None);
        } else {
            ui.set_enabled(self.enabled[last]);
            out.push(Some(ui.text_input_sized(
                Id::new("text"),
                &mut self.text,
                Vec2::new(80.0, 22.0),
            )));
        }
        out
    }

    fn submitted(&mut self, events: &[Event]) -> Vec<usize> {
        self.frame(events)
            .iter()
            .enumerate()
            .filter(|(_, r)| r.as_ref().is_some_and(|r| r.submitted))
            .map(|(i, _)| i)
            .collect()
    }

    fn center(&mut self, field: usize) -> anyhow::Result<Vec2> {
        self.frame(&[])[field]
            .as_ref()
            .map(|r| r.response.rect.center())
            .ok_or_else(|| anyhow::anyhow!("field {field} is hidden"))
    }

    /// Open `field` for typing: a double click on a number, a click on the text field.
    fn open(&mut self, field: usize) -> anyhow::Result<()> {
        let at = self.center(field)?;
        for events in [
            &[press(at), release(at)][..],
            &[press(at)],
            &[release(at)],
            &[],
        ] {
            drop(self.frame(events));
        }
        Ok(())
    }

    fn set_all(&mut self, enabled: bool, hidden: bool) {
        self.enabled.fill(enabled);
        self.hidden.fill(hidden);
    }
}

/// What can happen to fields between a key press and the frame that would act on it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Interruption {
    Disabled,
    Hidden,
    WindowLost,
}

/// Run `lasting` interrupted frames, the first one carrying `events`, then come back.
fn interrupt(form: &mut Form, how: Interruption, lasting: usize, events: &[Event]) -> Vec<usize> {
    let mut first = events.to_vec();
    match how {
        Interruption::Disabled => form.set_all(false, false),
        Interruption::Hidden => form.set_all(true, true),
        Interruption::WindowLost => first.insert(0, Event::Focused { focused: false }),
    }
    let mut submitted = Vec::new();
    for i in 0..lasting {
        submitted.extend(form.submitted(if i == 0 { &first } else { &[] }));
    }
    form.set_all(true, false);
    if how == Interruption::WindowLost {
        submitted.extend(form.submitted(&[Event::Focused { focused: true }]));
    }
    for _ in 0..3 {
        submitted.extend(form.submitted(&[]));
    }
    submitted
}

#[test]
fn an_enter_behind_a_tab_never_waits_for_a_field() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [Interruption::Disabled, Interruption::Hidden] {
        for lasting in [1, 2, 10, 100] {
            // With one field Tab stays; with two it moves to a field holding a draft.
            for fields in [1, 2] {
                let commits = vec![ENTER_ONLY; fields];
                let mut form = Form::new(&ctx, &commits);
                form.hidden[fields] = true;
                if fields == 2 {
                    form.open(1)?;
                    drop(form.frame(&[typed("7")]));
                }
                form.open(0)?;
                drop(form.frame(&[typed("5")]));
                let first = form.submitted(&[key(Key::Tab), key(Key::Enter)]);
                let later = interrupt(&mut form, how, lasting, &[]);
                anyhow::ensure!(
                    first.is_empty() && later.is_empty() && form.values.iter().all(|v| *v == 1.0),
                    "{how:?} {lasting} frames, {fields} fields: {first:?} {later:?} {:?}",
                    form.values
                );
            }
        }
    }
    Ok(())
}

#[test]
fn an_enter_pressed_during_an_interruption_is_not_kept() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [
        Interruption::Disabled,
        Interruption::Hidden,
        Interruption::WindowLost,
    ] {
        for lasting in [1, 2, 10] {
            let mut form = Form::new(&ctx, &[ENTER_ONLY]);
            form.open(0)?;
            drop(form.frame(&[typed("5")]));
            // With the window away the key cannot belong to it either.
            let events: &[Event] = if how == Interruption::WindowLost {
                &[]
            } else {
                &[key(Key::Enter)]
            };
            let later = interrupt(&mut form, how, lasting, events);
            anyhow::ensure!(
                later.is_empty() && form.values[0] == 1.0,
                "{how:?} {lasting}: {later:?} {:?}",
                form.values
            );
            // The draft is still there for a fresh Enter.
            form.open(0)?;
            anyhow::ensure!(form.submitted(&[key(Key::Enter)]) == [0], "{how:?}");
            anyhow::ensure!(form.values[0] == 5.0, "{how:?}: {:?}", form.values);
        }
    }
    Ok(())
}

#[test]
fn an_interrupted_draft_is_applied_by_enter_alone() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [
        Interruption::Disabled,
        Interruption::Hidden,
        Interruption::WindowLost,
    ] {
        for on_tab in [false, true] {
            let commit = NumberCommit {
                on_tab,
                on_blur: true,
            };
            for leave in [vec![press(Vec2::new(380.0, 280.0))], vec![key(Key::Tab)]] {
                let mut form = Form::new(&ctx, &[commit, commit]);
                form.open(0)?;
                drop(form.frame(&[typed("5")]));
                drop(interrupt(&mut form, how, 2, &[]));
                form.open(0)?;
                let mut submitted = form.submitted(&leave);
                for _ in 0..3 {
                    submitted.extend(form.submitted(&[]));
                }
                anyhow::ensure!(
                    submitted.is_empty() && form.values[0] == 1.0,
                    "{how:?} on_tab {on_tab} {leave:?}: {submitted:?} {:?}",
                    form.values
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_pending_focus_move_does_not_survive() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [
        Interruption::Disabled,
        Interruption::Hidden,
        Interruption::WindowLost,
    ] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY]);
        form.gui.request_focus(Id::new("text"));
        drop(interrupt(&mut form, how, 2, &[]));
        anyhow::ensure!(!form.gui.has_focus(Id::new("text")), "{how:?}: focus_next");
        // Tab out of the number field towards the text field.
        form.open(0)?;
        drop(form.frame(&[key(Key::Tab)]));
        drop(interrupt(&mut form, how, 2, &[]));
        let later = form.submitted(&[key(Key::Enter)]);
        if how != Interruption::WindowLost {
            anyhow::ensure!(
                !form.gui.has_focus(Id::new("text")) && later.is_empty(),
                "{how:?}: Tab arrived after all: {later:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_drag_does_not_resume_after_an_interruption() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [Interruption::Disabled, Interruption::Hidden] {
        for commit in [NumberCommit::default(), ENTER_ONLY] {
            let mut form = Form::new(&ctx, &[commit]);
            let from = form.center(0)?;
            drop(form.frame(&[press(from)]));
            drop(interrupt(&mut form, how, 2, &[]));
            let to = from + Vec2::new(40.0, 0.0);
            drop(form.frame(&[Event::MouseMotion {
                position: to.into(),
                delta: (40.0, 0.0),
                modifiers: Modifiers::default(),
                handled: false,
            }]));
            drop(form.frame(&[release(to)]));
            drop(form.frame(&[]));
            let applied = form.submitted(&[key(Key::Enter)]);
            anyhow::ensure!(
                form.values[0] == 1.0 && applied.is_empty(),
                "{how:?} {commit:?}: {:?} {applied:?}",
                form.values
            );
        }
    }
    Ok(())
}

#[test]
fn keys_behind_a_tab_do_not_outlast_where_they_were_pressed() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let text = Id::new("text");
    // The focused field was already unusable when Tab and Enter were pressed.
    for how in [Interruption::Disabled, Interruption::Hidden] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY]);
        form.open(0)?;
        match how {
            Interruption::Hidden => form.hidden[0] = true,
            _ => form.enabled[0] = false,
        }
        drop(form.frame(&[]));
        let mut submitted = form.submitted(&[key(Key::Tab), key(Key::Enter)]);
        for _ in 0..3 {
            submitted.extend(form.submitted(&[]));
        }
        anyhow::ensure!(submitted.is_empty(), "{how:?}: {submitted:?}");
    }
    // The application moves the focus before the Enter is acted on.
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Enter)]));
    form.gui.set_focus(Some(text));
    let submitted = form.submitted(&[]);
    anyhow::ensure!(submitted.is_empty(), "set_focus: {submitted:?}");
    // The field between two Tabs is disabled when the first one arrives.
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Tab), key(Key::Enter)]));
    form.enabled[1] = false;
    let mut submitted = Vec::new();
    for _ in 0..4 {
        submitted.extend(form.submitted(&[]));
    }
    anyhow::ensure!(
        submitted.is_empty() && !form.gui.wants_keyboard(),
        "the second Tab went on: {submitted:?}"
    );
    // Nor do the keys behind it wait for a focus the application asks for next.
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Tab), key(Key::Enter)]));
    form.enabled[1] = false;
    drop(form.frame(&[]));
    form.gui.request_focus(text);
    let submitted = form.submitted(&[]);
    anyhow::ensure!(submitted.is_empty(), "request_focus: {submitted:?}");
    Ok(())
}

#[test]
fn a_click_keeps_what_the_same_frame_typed_after_tab() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    let at = form.center(1)?;
    let first = form.submitted(&[
        press(at),
        release(at),
        key(Key::Tab),
        typed("7"),
        key(Key::Enter),
    ]);
    let later = form.submitted(&[]);
    anyhow::ensure!(
        first.is_empty() && later == [0] && form.values[0] == 7.0,
        "{first:?} {later:?} {:?}",
        form.values
    );
    // So does a field that Escape leaves.
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(1)?;
    drop(form.frame(&[key(Key::Escape), key(Key::Tab), typed("7"), key(Key::Enter)]));
    let later = form.submitted(&[]);
    anyhow::ensure!(later == [0] && form.values[0] == 7.0, "Escape: {later:?}");
    // What was typed a frame earlier does not follow the focus a drag takes back.
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    let at = form.center(1)?;
    drop(form.frame(&[press(at)]));
    drop(form.frame(&[key(Key::Tab), typed("7")]));
    drop(form.frame(&[]));
    anyhow::ensure!(form.text.is_empty(), "{:?}", form.text);
    Ok(())
}

fn motion(to: Vec2) -> Event {
    Event::MouseMotion {
        position: to.into(),
        delta: (30.0, 0.0),
        modifiers: Modifiers::default(),
        handled: false,
    }
}

#[test]
fn a_press_in_the_return_frame_starts_a_drag() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [Interruption::Disabled, Interruption::Hidden] {
        for commit in [NumberCommit::default(), ENTER_ONLY] {
            for lasting in [1, 2, 100] {
                let mut form = Form::new(&ctx, &[commit]);
                let from = form.center(0)?;
                // A drag that the interruption cuts off, then a new press on return.
                drop(form.frame(&[press(from - Vec2::new(10.0, 0.0))]));
                match how {
                    Interruption::Hidden => form.set_all(true, true),
                    _ => form.set_all(false, false),
                }
                for _ in 0..lasting {
                    drop(form.frame(&[release(from)]));
                }
                form.set_all(true, false);
                drag(&mut form, 0, from, commit)
                    .map_err(|e| anyhow::anyhow!("{how:?} {lasting} {commit:?}: {e}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn a_cut_off_drag_edits_nothing_in_the_return_frame() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [Interruption::Disabled, Interruption::Hidden] {
        for commit in [NumberCommit::default(), ENTER_ONLY] {
            for released in [false, true] {
                let mut form = Form::new(&ctx, &[commit]);
                let from = form.center(0)?;
                drop(form.frame(&[press(from)]));
                match how {
                    Interruption::Hidden => form.set_all(true, true),
                    _ => form.set_all(false, false),
                }
                drop(form.frame(&[]));
                form.set_all(true, false);
                // The button was held all along; it moves as the field comes back.
                let to = from + Vec2::new(30.0, 0.0);
                let mut events = vec![motion(to)];
                if released {
                    events.push(release(to));
                }
                drop(form.frame(&events));
                drop(form.frame(&[release(to)]));
                let submitted = form.submitted(&[key(Key::Enter)]);
                anyhow::ensure!(
                    form.values[0] == 1.0 && submitted.is_empty(),
                    "{how:?} released {released} {commit:?}: {:?} {submitted:?}",
                    form.values
                );
            }
        }
    }
    Ok(())
}

/// Press on number `field`, move and release: the value follows, at once or on Enter.
fn drag(form: &mut Form, field: usize, from: Vec2, commit: NumberCommit) -> anyhow::Result<()> {
    let to = from + Vec2::new(30.0, 0.0);
    drop(form.frame(&[press(from)]));
    drop(form.frame(&[motion(to)]));
    drop(form.frame(&[release(to)]));
    if commit == ENTER_ONLY {
        anyhow::ensure!(form.values[field] == 1.0, "before Enter: {:?}", form.values);
        anyhow::ensure!(form.submitted(&[key(Key::Enter)]) == [field], "no submit");
    }
    anyhow::ensure!(form.values[field] == 4.0, "{:?}", form.values);
    Ok(())
}

/// After any history: end every interruption in one frame and act in that same frame.
/// Nothing of what that frame holds may be lost.
fn input_of_a_return_frame_arrives(
    form: &mut Form,
    random: &mut Random,
    window_focused: bool,
    centers: &[Vec2],
) -> anyhow::Result<bool> {
    // Let the last click and any drag run out; the fields stay as they were left.
    drop(form.frame(&[release(Vec2::new(390.0, 290.0))]));
    for _ in 0..30 {
        drop(form.frame(&[]));
    }
    form.set_all(true, false);
    let mut events = Vec::new();
    if !window_focused {
        events.push(Event::Focused { focused: true });
    }
    if random.one_in(3) {
        let field = usize::from(random.one_in(2));
        let commit = form.commits[field];
        form.values[field] = 1.0;
        let from = centers[field];
        let to = from + Vec2::new(30.0, 0.0);
        events.push(press(from));
        let typing = form.frame(&events)[field]
            .as_ref()
            .is_some_and(|r| r.response.id != form.ids[field]);
        // A kept draft makes this a selection in its text, not a drag.
        if typing {
            drop(form.frame(&[release(from)]));
            return Ok(false);
        }
        drop(form.frame(&[motion(to)]));
        drop(form.frame(&[release(to)]));
        if commit == ENTER_ONLY {
            let submitted = form.submitted(&[key(Key::Enter)]);
            anyhow::ensure!(submitted == [field], "drag: {submitted:?}");
        }
        anyhow::ensure!(form.values[field] == 4.0, "drag: {:?}", form.values);
        return Ok(true);
    }
    let text = centers[2];
    events.extend([press(text), release(text)]);
    form.text.clear();
    if random.one_in(2) {
        events.extend([typed("q"), key(Key::Enter)]);
        let submitted = form.submitted(&events);
        anyhow::ensure!(
            form.text == "q" && submitted.contains(&2),
            "typing into the clicked field: {:?} {submitted:?}",
            form.text
        );
    } else {
        // Tab wraps from the text field to the first number; Escape leaves the text
        // field first, and Tab then starts from the first field.
        let escape = random.one_in(2);
        if escape {
            events.push(key(Key::Escape));
        }
        events.extend([key(Key::Tab), typed("7"), key(Key::Enter)]);
        form.values[0] = 1.0;
        drop(form.frame(&events));
        let submitted = form.submitted(&[]);
        anyhow::ensure!(
            submitted.contains(&0) && form.values[0] == 7.0,
            "behind Tab (Escape {escape}): {submitted:?} {:?}",
            form.values
        );
    }
    Ok(false)
}

/// xorshift64.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// Random typing, clicking and interruptions on a number, a drag and a text field.
/// A submit needs an Enter pressed for the field as it is now.
#[test]
fn random_sequences_submit_only_from_a_current_enter() -> anyhow::Result<()> {
    const FIELDS: usize = 3;
    let ctx = WgpuContext::new_blocking(None)?;
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut seen = 0_usize;
    let mut returns = Random(0x9e37_79b9_7f4a_7c15);
    let mut drags = 0_usize;
    for run in 0..300 {
        let number = NumberCommit {
            on_tab: random.one_in(2),
            on_blur: random.one_in(2),
        };
        let mut form = Form::new(&ctx, &[number, ENTER_ONLY]);
        let mut centers = [Vec2::ZERO; FIELDS];
        for (i, center) in centers.iter_mut().enumerate() {
            *center = form.center(i)?;
        }
        let mut focused_window = true;
        // An Enter that followed a Tab in the previous frame, for the field it moved to.
        let mut behind_tab = false;
        // Whether the field's draft may still be applied by leaving it.
        let mut fresh = [false; FIELDS];
        let mut script = Vec::new();
        // Whether the button went down since the field's last interruption.
        let mut pressed_since = [false; FIELDS];
        for frame in 0..80 {
            if returns.one_in(20) {
                let dragged = input_of_a_return_frame_arrives(
                    &mut form,
                    &mut returns,
                    focused_window,
                    &centers,
                )
                .map_err(|error| {
                    let tail = script[script.len().saturating_sub(8)..].join("\n");
                    anyhow::anyhow!("run {run} frame {frame} {number:?}: {error}\n{tail}")
                })?;
                drags += usize::from(dragged);
                focused_window = true;
                behind_tab = false;
                fresh = [false; FIELDS];
                pressed_since = [false; FIELDS];
            }
            for i in 0..FIELDS {
                if random.one_in(if form.enabled[i] { 12 } else { 2 }) {
                    form.enabled[i] = !form.enabled[i];
                }
                if random.one_in(if form.hidden[i] { 2 } else { 25 }) {
                    form.hidden[i] = !form.hidden[i];
                }
            }
            let mut events = Vec::new();
            let mut lost = false;
            if random.one_in(if focused_window { 25 } else { 3 }) {
                focused_window = !focused_window;
                lost = !focused_window;
                events.push(Event::Focused {
                    focused: focused_window,
                });
            }
            if focused_window {
                let at = centers[usize::try_from(random.below(3)).unwrap_or(0)];
                match random.below(10) {
                    0 => events.extend([press(at), release(at)]),
                    1 => events.push(press(at)),
                    2 => events.push(release(at + Vec2::new(30.0, 0.0))),
                    3 => events.extend([press(Vec2::new(390.0, 290.0))]),
                    4 => events.push(motion(at + Vec2::new(30.0, 0.0))),
                    _ => {
                        for _ in 0..random.below(4) {
                            let next = match random.below(5) {
                                0 => key(Key::Tab),
                                1 | 2 => key(Key::Enter),
                                _ => typed("7"),
                            };
                            // One Tab a frame keeps the rest one frame behind.
                            let tab =
                                |e: &Event| matches!(e, Event::KeyPress { key: Key::Tab, .. });
                            if !(tab(&next) && events.iter().any(tab)) {
                                events.push(next);
                            }
                        }
                    }
                }
            }
            let is = |e: &Event, k: Key| matches!(e, Event::KeyPress { key, .. } if *key == k);
            let enter = events.iter().any(|e| is(e, Key::Enter));
            let tab = events.iter().position(|e| is(e, Key::Tab));
            let text = events.iter().any(|e| matches!(e, Event::Text { .. }));
            script.push(format!(
                "{frame}: enabled {:?} hidden {:?} {}",
                form.enabled,
                form.hidden,
                events
                    .iter()
                    .map(|e| match e {
                        Event::KeyPress { key, .. } => format!("{key:?}"),
                        Event::MousePress { position, .. } => format!("down{position:?}"),
                        Event::MouseRelease { .. } => "up".to_owned(),
                        Event::MouseMotion { position, .. } => format!("move{position:?}"),
                        Event::Focused { focused } => format!("window {focused}"),
                        _ => "text".to_owned(),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
            let press = events.iter().any(|e| matches!(e, Event::MousePress { .. }));
            let before = form.values.clone();
            let responses = form.frame(&events);
            for i in 0..FIELDS {
                let interrupted = !form.enabled[i] || form.hidden[i] || !focused_window || lost;
                pressed_since[i] = !interrupted && (pressed_since[i] || press);
                if interrupted {
                    fresh[i] = false;
                } else if text {
                    fresh[i] = true;
                }
                let Some(response) = &responses[i] else {
                    continue;
                };
                // Without a submit only a drag changes a value.
                if i < before.len() && form.values[i] != before[i] && !response.submitted {
                    anyhow::ensure!(
                        pressed_since[i],
                        "run {run} field {i} {number:?} dragged by an old press:\n{}",
                        script[script.len().saturating_sub(8)..].join("\n")
                    );
                }
                if !response.submitted {
                    continue;
                }
                seen += 1;
                let on_tab = i == 0 && number.on_tab && tab.is_some();
                let allowed = form.enabled[i]
                    && focused_window
                    && if response.blurred {
                        fresh[i]
                    } else {
                        enter || behind_tab || (on_tab && fresh[i])
                    };
                anyhow::ensure!(
                    allowed,
                    "run {run} field {i} {number:?} blurred {}:\n{}",
                    response.blurred,
                    script[script.len().saturating_sub(8)..].join("\n")
                );
            }
            behind_tab =
                !lost && tab.is_some_and(|at| events[at..].iter().any(|e| is(e, Key::Enter)));
        }
    }
    anyhow::ensure!(drags > 50, "hardly any drag was tried: {drags}");
    anyhow::ensure!(seen > 100, "the sequences hardly ever submit: {seen}");
    Ok(())
}
