//! Input that was waiting for a field must never act on it later.

use glam::Vec2;

use super::{Gui, Id, ModalPolicy, NumberCommit, Range, Rect, TextResponse};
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
    modal: bool,
    popup: bool,
    /// A number and a text field inside whichever covering layer is open.
    top_value: f32,
    top_text: String,
    top_submitted: bool,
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
            modal: false,
            popup: false,
            top_value: 0.0,
            top_text: String::new(),
            top_submitted: false,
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
        self.gui.set_open(Id::new("popup"), self.popup);
        self.gui.begin_frame(events, 400, 300, 0.016);
        self.top_submitted = false;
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
        ui.set_enabled(true);
        let (value, text, submitted) = (
            &mut self.top_value,
            &mut self.top_text,
            &mut self.top_submitted,
        );
        let mut top = |ui: &mut super::Ui<'_>| {
            ui.set_next_id("top number");
            *submitted |= ui
                .drag_value_edit_with(value, 0.1, Range::new(-100.0, 100.0), 1, ENTER_ONLY)
                .submitted;
            *submitted |= ui
                .text_input_sized(Id::new("top text"), text, Vec2::new(80.0, 22.0))
                .submitted;
        };
        ui.popup(
            Id::new("popup"),
            Rect::new(200.0, 180.0, 10.0, 10.0),
            Vec2::new(120.0, 80.0),
            &mut top,
        );
        let _ = super::modal(
            &mut self.gui,
            Id::new("modal"),
            Vec2::new(150.0, 100.0),
            &mut top,
        );
        out
    }

    fn set_modal(&mut self, open: bool) {
        self.modal = open;
        if open {
            self.gui.open_modal(Id::new("modal"), ModalPolicy::Locked);
        } else {
            self.gui.set_modal(None);
        }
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
    Modal,
    Popup,
}

/// Run `lasting` interrupted frames, the first one carrying `events`, then come back.
fn interrupt(form: &mut Form, how: Interruption, lasting: usize, events: &[Event]) -> Vec<usize> {
    let mut first = events.to_vec();
    match how {
        Interruption::Disabled => form.set_all(false, false),
        Interruption::Hidden => form.set_all(true, true),
        Interruption::WindowLost => first.insert(0, Event::Focused { focused: false }),
        Interruption::Modal => form.set_modal(true),
        Interruption::Popup => {
            form.popup = true;
            form.gui.set_open(Id::new("popup"), true);
        }
    }
    let mut submitted = Vec::new();
    for i in 0..lasting {
        submitted.extend(form.submitted(if i == 0 { &first } else { &[] }));
    }
    form.set_all(true, false);
    form.set_modal(false);
    form.popup = false;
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
    for how in [
        Interruption::Disabled,
        Interruption::Hidden,
        Interruption::Modal,
        Interruption::Popup,
    ] {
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
        Interruption::Modal,
        Interruption::Popup,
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
        Interruption::Modal,
        Interruption::Popup,
    ] {
        // A field that leaving commits is handed over instead: see
        // `an_interrupted_draft_that_is_left_is_handed_over_as_a_blur`.
        for commit in [ENTER_ONLY, BLUR_ONLY_WITH_ENTER_TAB] {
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
                    "{how:?} {commit:?} {leave:?}: {submitted:?} {:?}",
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
        Interruption::Modal,
        Interruption::Popup,
    ] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY]);
        form.gui.request_focus(Id::new("text"));
        drop(interrupt(&mut form, how, 2, &[]));
        // A focus move may stay, as the place Tab goes on from; a request made as the
        // window goes does not.
        anyhow::ensure!(
            how != Interruption::WindowLost || !form.gui.has_focus(Id::new("text")),
            "{how:?}: focus_next"
        );
        drop(form.frame(&[key(Key::Escape)]));
        // Tab out of the number field towards the text field.
        form.open(0)?;
        drop(form.frame(&[key(Key::Tab), typed("z"), key(Key::Enter)]));
        let mut later = interrupt(&mut form, how, 2, &[]);
        later.extend(form.submitted(&[]));
        // The Tab counts, what was typed behind it does not.
        // A modal takes the focus with it.
        let moved = form.gui.has_focus(Id::new("text")) != (how == Interruption::Modal);
        anyhow::ensure!(
            later.is_empty() && form.text.is_empty() && moved,
            "{how:?}: {later:?} {:?}",
            form.text
        );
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
    // The destination was unusable when Tab and Enter were pressed.
    for how in [Interruption::Disabled, Interruption::Hidden] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
        form.open(0)?;
        match how {
            Interruption::Hidden => form.hidden[1] = true,
            _ => form.enabled[1] = false,
        }
        let mut submitted = form.submitted(&[key(Key::Tab), key(Key::Enter)]);
        form.set_all(true, false);
        for _ in 0..3 {
            submitted.extend(form.submitted(&[]));
        }
        anyhow::ensure!(
            !submitted.contains(&1) && (how == Interruption::Hidden || submitted.is_empty()),
            "{how:?}: {submitted:?}"
        );
    }
    // The application moves the focus before the Enter is acted on.
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Enter)]));
    form.gui.set_focus(Some(text));
    let submitted = form.submitted(&[]);
    anyhow::ensure!(submitted.is_empty(), "set_focus: {submitted:?}");
    // The field between two Tabs is disabled when the first one arrives: the second
    // Tab goes on from it.
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), typed("8"), key(Key::Tab), typed("t")]));
    form.enabled[1] = false;
    for _ in 0..4 {
        drop(form.frame(&[]));
    }
    anyhow::ensure!(
        form.values == [1.0, 1.0] && form.text == "t",
        "the second Tab: {:?} {:?}",
        form.values,
        form.text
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
    form.set_modal(false);
    form.popup = false;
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

const BOTH: NumberCommit = NumberCommit {
    on_tab: true,
    on_blur: true,
};
const BLUR: NumberCommit = NumberCommit {
    on_tab: false,
    on_blur: true,
};

#[test]
fn a_host_that_blinks_disabled_leaves_the_user_where_tab_put_them() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    // Three fields; the host disables all of them for the frame after a commit.
    for (burst, want) in [(false, [5.0, 7.0, 9.0]), (true, [5.0, 1.0, 9.0])] {
        let mut form = Form::new(&ctx, &[BOTH, BOTH, BOTH]);
        form.open(0)?;
        drop(form.frame(&[typed("5")]));
        anyhow::ensure!(form.submitted(&[key(Key::Tab)]) == [0]);
        form.set_all(false, false);
        // Typed while nothing takes input, it goes nowhere.
        let during = if burst { vec![typed("7")] } else { vec![] };
        drop(form.frame(&during));
        form.set_all(true, false);
        drop(form.frame(&[]));
        if !burst {
            drop(form.frame(&[typed("7")]));
        }
        drop(form.frame(&[key(Key::Tab)]));
        drop(form.frame(&[]));
        drop(form.frame(&[typed("9")]));
        drop(form.frame(&[key(Key::Enter)]));
        anyhow::ensure!(form.values == want, "burst {burst}: {:?}", form.values);
    }
    Ok(())
}

#[test]
fn tab_to_a_field_disabled_for_a_frame_does_not_pass_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR, BLUR, BLUR]);
    form.open(0)?;
    form.enabled[1] = false;
    drop(form.frame(&[key(Key::Tab)]));
    form.enabled[1] = true;
    drop(form.frame(&[]));
    drop(form.frame(&[typed("7"), key(Key::Enter)]));
    anyhow::ensure!(form.values == [1.0, 7.0, 1.0], "{:?}", form.values);
    Ok(())
}

#[test]
fn the_tab_position_outlasts_a_destination_that_goes_away() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for hide in [false, true] {
        let mut form = Form::new(&ctx, &[BLUR, BLUR, BLUR]);
        form.open(0)?;
        drop(form.frame(&[key(Key::Tab), typed("5")]));
        // The destination vanishes, or goes grey for good, as it is reached.
        if hide {
            form.hidden[1] = true;
        } else {
            form.enabled[1] = false;
        }
        for _ in 0..100 {
            drop(form.frame(&[]));
        }
        drop(form.frame(&[key(Key::Tab)]));
        drop(form.frame(&[]));
        drop(form.frame(&[typed("7"), key(Key::Enter)]));
        anyhow::ensure!(
            form.values == [1.0, 1.0, 7.0],
            "hide {hide}: {:?}",
            form.values
        );
    }
    Ok(())
}

#[test]
fn a_tab_still_counts_when_the_window_is_lost_behind_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR, BLUR, BLUR]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), typed("5"), key(Key::Enter)]));
    drop(form.frame(&[Event::Focused { focused: false }]));
    drop(form.frame(&[Event::Focused { focused: true }]));
    drop(form.frame(&[typed("7"), key(Key::Enter)]));
    anyhow::ensure!(form.values == [1.0, 7.0, 1.0], "{:?}", form.values);
    Ok(())
}

#[test]
fn a_refused_tab_drops_what_was_typed_behind_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BOTH, BOTH]);
    form.open(0)?;
    drop(form.frame(&[typed("x")]));
    drop(form.frame(&[key(Key::Tab), typed("7")]));
    drop(form.frame(&[]));
    // The draft is still "x": nothing meant for the next field was added to it.
    drop(form.frame(&[key(Key::Backspace), typed("3"), key(Key::Enter)]));
    anyhow::ensure!(form.values == [3.0, 1.0], "{:?}", form.values);
    Ok(())
}

#[test]
fn a_window_blink_within_one_frame_is_an_interruption() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for click in [false, true] {
        let mut form = Form::new(&ctx, &[BLUR_ONLY_WITH_ENTER_TAB, BOTH]);
        form.open(0)?;
        drop(form.frame(&[typed("5")]));
        drop(form.frame(&[
            Event::Focused { focused: false },
            Event::Focused { focused: true },
        ]));
        let elsewhere = Vec2::new(390.0, 290.0);
        let leave = if click {
            vec![press(elsewhere), release(elsewhere)]
        } else {
            vec![key(Key::Tab)]
        };
        let mut submitted = form.submitted(&leave);
        for _ in 0..3 {
            submitted.extend(form.submitted(&[]));
        }
        anyhow::ensure!(
            submitted.is_empty() && form.values[0] == 1.0,
            "click {click}: {submitted:?} {:?}",
            form.values
        );
    }
    Ok(())
}

#[test]
fn nothing_typed_while_the_window_is_away_is_applied_on_its_own() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR_ONLY_WITH_ENTER_TAB]);
    form.open(0)?;
    drop(form.frame(&[Event::Focused { focused: false }]));
    drop(form.frame(&[typed("5")]));
    drop(form.frame(&[Event::Focused { focused: true }]));
    let mut submitted = form.submitted(&[key(Key::Tab)]);
    for _ in 0..3 {
        submitted.extend(form.submitted(&[]));
    }
    anyhow::ensure!(
        submitted.is_empty() && form.values[0] == 1.0,
        "{submitted:?} {:?}",
        form.values
    );
    Ok(())
}

#[test]
fn a_tab_with_nowhere_to_go_keeps_nothing_behind_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR]);
    form.open(0)?;
    // Nothing on screen for the frame the Tab is pressed in.
    form.set_all(true, true);
    drop(form.frame(&[key(Key::Tab), typed("7"), key(Key::Enter)]));
    form.set_all(true, false);
    for _ in 0..3 {
        drop(form.frame(&[]));
    }
    drop(form.frame(&[key(Key::Enter)]));
    anyhow::ensure!(form.values[0] == 1.0, "{:?}", form.values);
    Ok(())
}

#[test]
fn typing_at_a_disabled_draft_does_not_make_it_an_entry() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(0)?;
    form.enabled[0] = false;
    drop(form.frame(&[typed("5")]));
    // The host moved the value meanwhile: the draft still shows the old one.
    form.values[0] = 2.0;
    form.enabled[0] = true;
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Enter)]));
    anyhow::ensure!(form.values[0] == 2.0, "{:?}", form.values);
    Ok(())
}

#[test]
fn focusing_the_field_already_focused_keeps_what_is_on_its_way() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let (a, b) = (Id::new("a"), Id::new("b"));
    let mut texts = [String::new(), String::new()];
    let frame = |gui: &mut Gui, texts: &mut [String; 2], keep: bool, events: &[Event]| {
        gui.begin_frame(events, 400, 300, 0.016);
        if keep {
            gui.set_focus(Some(b));
        }
        let mut ui = gui.root();
        for (id, text) in [a, b].into_iter().zip(texts) {
            let _ = ui.text_input_sized(id, text, Vec2::new(80.0, 22.0));
        }
    };
    frame(&mut gui, &mut texts, false, &[]);
    gui.set_focus(Some(a));
    frame(&mut gui, &mut texts, false, &[key(Key::Tab), typed("z")]);
    frame(&mut gui, &mut texts, true, &[]);
    anyhow::ensure!(texts == [String::new(), "z".to_owned()], "{texts:?}");
    Ok(())
}

#[test]
fn a_focus_request_made_in_the_background_is_kept() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    drop(form.frame(&[Event::Focused { focused: false }]));
    form.gui.request_focus(Id::new("text"));
    drop(form.frame(&[]));
    drop(form.frame(&[Event::Focused { focused: true }]));
    drop(form.frame(&[typed("z")]));
    anyhow::ensure!(form.text == "z", "{:?}", form.text);
    Ok(())
}

#[test]
fn bookkeeping_for_fields_long_gone_is_dropped() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut value = 0.0;
    for n in 0..500_u64 {
        gui.begin_frame(&[], 400, 300, 0.016);
        let mut ui = gui.root();
        ui.set_next_id(("n", n));
        let _ = ui.drag_value_edit(&mut value, 0.1, Range::new(0.0, 1.0), 1);
    }
    let kept = gui.fields_kept();
    anyhow::ensure!(kept < 200, "{kept}");
    Ok(())
}

/// The second Tab of one frame is acted on a frame later, but goes where it pointed
/// when it was pressed.
#[test]
fn a_field_hidden_while_a_burst_is_acted_on_is_not_passed_over() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR, BLUR, BLUR]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Tab), typed("7"), key(Key::Enter)]));
    form.hidden[2] = true;
    for _ in 0..4 {
        drop(form.frame(&[]));
    }
    anyhow::ensure!(
        form.values == [1.0, 1.0, 1.0] && form.text.is_empty(),
        "{:?} {:?}",
        form.values,
        form.text
    );
    Ok(())
}

/// The user's side of it: Tab goes to the next field on screen, and what is typed then
/// is meant for that one. Each field has a digit of its own; a field may only ever
/// hold its own.
#[test]
fn a_typed_value_never_lands_in_another_field() -> anyhow::Result<()> {
    const FIELDS: usize = 3;
    let ctx = WgpuContext::new_blocking(None)?;
    let mut random = Random(0xd1b5_4a32_d192_ed03);
    let (mut arrived, mut commits) = (0_usize, 0_usize);
    for run in 0..400 {
        let commit = [ENTER_ONLY, BLUR, BOTH][usize::try_from(run % 3).unwrap_or(0)];
        let mut form = Form::new(&ctx, &[commit, commit]);
        form.values = vec![0.0; 2];
        let text = form.center(2)?;
        drop(form.frame(&[]));
        // Where the user believes they are; `None` until they click the text field.
        let mut user: Option<usize> = None;
        let mut typed_here = false;
        let mut focused = true;
        let mut script = Vec::new();
        let mut disabled_for = [0_u8; FIELDS];
        for frame in 0..60 {
            // Blinks only: a field off for long is skipped by Tab, which is another
            // test's business.
            for i in 0..FIELDS {
                if disabled_for[i] > 0 {
                    disabled_for[i] -= 1;
                } else if random.one_in(10) {
                    disabled_for[i] = 1 + u8::from(random.one_in(3));
                }
                form.enabled[i] = disabled_for[i] == 0;
                form.hidden[i] = random.one_in(14);
            }
            let calm = form.enabled.iter().all(|e| *e) && form.hidden.iter().all(|h| !h);
            let mut events = Vec::new();
            if !focused {
                if random.one_in(2) {
                    events.push(Event::Focused { focused: true });
                    focused = true;
                }
            } else if random.one_in(25) {
                events.push(Event::Focused { focused: false });
                if random.one_in(2) {
                    events.push(Event::Focused { focused: true });
                } else {
                    focused = false;
                }
            }
            if focused && user.is_none() {
                if calm && random.one_in(2) {
                    events.extend([press(text), release(text)]);
                    user = Some(2);
                    typed_here = false;
                }
            } else if focused {
                for _ in 0..=random.below(3) {
                    let Some(at) = user else { break };
                    match random.below(8) {
                        0..=2 => {
                            let next = (1..=FIELDS)
                                .map(|step| (at + step) % FIELDS)
                                .find(|i| !form.hidden[*i]);
                            user = next;
                            typed_here = false;
                            events.push(key(Key::Tab));
                            arrived += 1;
                        }
                        3..=5 if !typed_here => {
                            events.push(typed(["1", "2", "3"][at]));
                            typed_here = true;
                        }
                        6 => {
                            events.push(key(Key::Enter));
                            user = None;
                        }
                        // A click on the text field, with keys before and after it.
                        7 if calm => {
                            events.extend([press(text), release(text)]);
                            user = Some(2);
                            typed_here = false;
                        }
                        _ => break,
                    }
                }
            }
            script.push(format!(
                "{frame}: enabled {:?} hidden {:?} user {user:?} {:?}",
                form.enabled,
                form.hidden,
                events
                    .iter()
                    .map(|e| match e {
                        Event::KeyPress { key, .. } => format!("{key:?}"),
                        Event::Text { text } => format!("'{text}'"),
                        Event::Focused { focused } => format!("window {focused}"),
                        _ => "mouse".to_owned(),
                    })
                    .collect::<Vec<_>>()
            ));
            let before = form.values.clone();
            drop(form.frame(&events));
            commits += usize::from(before != form.values);
            let own = |shown: &str, digit: char| {
                shown.chars().all(|c| c == digit || c == '0' || c == '.')
            };
            anyhow::ensure!(
                own(&form.values[0].to_string(), '1')
                    && own(&form.values[1].to_string(), '2')
                    && form.text.chars().all(|c| c == '3'),
                "run {run} {commit:?}: {:?} {:?}\n{}",
                form.values,
                form.text,
                script[script.len().saturating_sub(24)..].join("\n")
            );
        }
    }
    anyhow::ensure!(
        arrived > 1000 && commits > 200,
        "too few: {arrived} {commits}"
    );
    Ok(())
}

#[test]
fn a_covering_layer_takes_what_its_opening_frame_holds() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for modal in [true, false] {
        for commit in [ENTER_ONLY, BLUR, BOTH] {
            let mut form = Form::new(&ctx, &[commit]);
            // The field underneath has the focus and a draft when the layer opens.
            form.open(0)?;
            drop(form.frame(&[typed("5")]));
            if modal {
                form.set_modal(true);
            } else {
                form.popup = true;
                form.gui.set_open(Id::new("popup"), true);
            }
            drop(form.frame(&[key(Key::Tab), typed("7"), key(Key::Enter)]));
            drop(form.frame(&[]));
            // The layer takes the field's focus, so one that leaving commits is handed
            // over, unless a Tab came with it that does not commit this field.
            let left = commit.on_blur && commit.on_tab;
            let below = if left { 5.0 } else { 1.0 };
            anyhow::ensure!(
                form.top_submitted && form.top_value == 7.0 && form.values[0] == below,
                "modal {modal} {commit:?}: {} {} {:?}",
                form.top_submitted,
                form.top_value,
                form.values
            );
            // Nothing left over in the layer reaches the field when the layer closes.
            drop(form.frame(&[key(Key::Tab), key(Key::Enter)]));
            form.set_modal(false);
            form.popup = false;
            let mut submitted = Vec::new();
            for _ in 0..4 {
                submitted.extend(form.submitted(&[]));
            }
            anyhow::ensure!(
                submitted.is_empty() && form.values[0] == below,
                "closing, modal {modal} {commit:?}: {submitted:?} {:?}",
                form.values
            );
        }
    }
    Ok(())
}

/// The layer opens in the frame after a Tab and an Enter: the field below gets neither.
#[test]
fn a_layer_opening_behind_a_tab_stops_what_was_on_its_way() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for modal in [true, false] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
        form.open(1)?;
        drop(form.frame(&[typed("7")]));
        form.open(0)?;
        drop(form.frame(&[typed("5")]));
        drop(form.frame(&[key(Key::Tab), key(Key::Enter)]));
        if modal {
            form.set_modal(true);
        } else {
            form.popup = true;
            form.gui.set_open(Id::new("popup"), true);
        }
        let mut submitted = Vec::new();
        for _ in 0..3 {
            submitted.extend(form.submitted(&[]));
        }
        form.set_modal(false);
        form.popup = false;
        for _ in 0..3 {
            submitted.extend(form.submitted(&[]));
        }
        anyhow::ensure!(
            submitted.is_empty() && form.values == [1.0, 1.0],
            "modal {modal}: {submitted:?} {:?}",
            form.values
        );
    }
    Ok(())
}

#[test]
fn a_drag_does_not_outlast_the_typing_that_replaced_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BOTH]);
    let from = form.center(0)?;
    // The button stays down while Tab turns the field into a text field.
    drop(form.frame(&[press(from)]));
    drop(form.frame(&[key(Key::Tab)]));
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Escape)]));
    let to = from + Vec2::new(30.0, 0.0);
    drop(form.frame(&[Event::MouseMotion {
        position: to.into(),
        delta: (30.0, 0.0),
        modifiers: Modifiers::default(),
        handled: false,
    }]));
    anyhow::ensure!(form.values[0] == 1.0, "{:?}", form.values);
    Ok(())
}

#[test]
fn a_field_left_by_the_second_tab_of_a_frame_commits_as_usual() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(
        &ctx,
        &[NumberCommit {
            on_tab: true,
            on_blur: false,
        }; 3],
    );
    form.open(0)?;
    let mut submitted = form.submitted(&[key(Key::Tab), typed("5"), key(Key::Tab)]);
    for _ in 0..4 {
        submitted.extend(form.submitted(&[]));
    }
    anyhow::ensure!(
        submitted == [1] && form.values == [1.0, 5.0, 1.0],
        "{submitted:?} {:?}",
        form.values
    );
    Ok(())
}

#[test]
fn a_modal_takes_a_tab_on_its_way_with_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Tab)]));
    form.set_modal(true);
    drop(form.frame(&[typed("7"), key(Key::Enter)]));
    drop(form.frame(&[]));
    anyhow::ensure!(
        !form.gui.has_focus(Id::new("text")) && !form.gui.has_focus(form.ids[0]),
        "the Tab moved on under the modal"
    );
    anyhow::ensure!(
        form.top_value == 0.0 && !form.top_submitted && form.top_text.is_empty(),
        "{} {:?}",
        form.top_value,
        form.top_text
    );
    Ok(())
}

#[test]
fn a_tab_in_the_frame_that_dismisses_a_modal_reaches_nothing_below() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.gui.open_modal(Id::new("modal"), ModalPolicy::Dismiss);
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Escape), key(Key::Tab), typed("7"), key(Key::Enter)]));
    let mut submitted = Vec::new();
    for _ in 0..3 {
        submitted.extend(form.submitted(&[]));
    }
    anyhow::ensure!(
        submitted.is_empty() && form.values[0] == 1.0 && form.text.is_empty(),
        "{submitted:?} {:?}",
        form.values
    );
    Ok(())
}

#[test]
fn what_is_typed_as_a_modal_is_dismissed_does_not_reach_below() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    gui.open_modal(Id::new("modal"), ModalPolicy::Dismiss);
    gui.begin_frame(&[], 400, 300, 0.016);
    gui.begin_frame(&[typed("z")], 400, 300, 0.016);
    // The application closes the modal and hands the focus below in the very same frame.
    gui.set_modal(None);
    gui.set_focus(Some(Id::new("text")));
    let mut text = String::new();
    let _ = (gui
        .root()
        .text_input_sized(Id::new("text"), &mut text, Vec2::new(80.0, 22.0)),);
    anyhow::ensure!(text.is_empty(), "{text:?}");
    Ok(())
}

#[test]
fn typing_at_a_covered_draft_does_not_make_it_an_entry() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(0)?;
    form.popup = true;
    form.gui.set_open(Id::new("popup"), true);
    drop(form.frame(&[typed("5")]));
    // The application moved the value meanwhile: the draft still shows the old one.
    form.values[0] = 2.0;
    form.popup = false;
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Enter)]));
    anyhow::ensure!(form.values[0] == 2.0, "{:?}", form.values);
    Ok(())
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
        // Whether text was entered that no report has handed over yet.
        let mut pending = [false; FIELDS];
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
            if random.one_in(if form.modal { 2 } else { 30 }) {
                let open = !form.modal;
                form.set_modal(open);
                behind_tab &= !open;
            }
            if random.one_in(if form.popup { 2 } else { 30 }) {
                form.popup = !form.popup;
                form.gui.set_open(Id::new("popup"), form.popup);
                behind_tab &= !form.popup;
            }
            let covered = form.modal || form.popup;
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
                        // Keys and a click in one frame.
                        if random.below(3) == 0 {
                            events.extend([press(at), release(at)]);
                        }
                    }
                }
            }
            let is = |e: &Event, k: Key| matches!(e, Event::KeyPress { key, .. } if *key == k);
            let enter = events.iter().any(|e| is(e, Key::Enter));
            let tab = events.iter().position(|e| is(e, Key::Tab));
            let text = events.iter().any(|e| matches!(e, Event::Text { .. }));
            script.push(format!(
                "{frame}: covered {covered} enabled {:?} hidden {:?} {}",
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
                let interrupted =
                    !form.enabled[i] || form.hidden[i] || !focused_window || lost || covered;
                // What a layer does to a held pointer is the capture's business, not this test's.
                let cut = !form.enabled[i] || form.hidden[i] || !focused_window || lost;
                pressed_since[i] = !cut && (pressed_since[i] || press);
                if interrupted {
                    fresh[i] = false;
                } else if text {
                    fresh[i] = true;
                }
                pending[i] |= text;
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
                    && if response.blurred {
                        // Leaving hands a draft over, interrupted or not, once.
                        number.on_blur && core::mem::take(&mut pending[i])
                    } else {
                        !covered && focused_window && (enter || behind_tab || (on_tab && fresh[i]))
                    };
                if !response.blurred {
                    pending[i] = false;
                }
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

const BLUR_ONLY_WITH_ENTER_TAB: NumberCommit = NumberCommit {
    on_tab: true,
    on_blur: false,
};

/// Every report a number field makes: `(field, value, blurred)`.
fn reports(form: &mut Form, events: &[Event]) -> Vec<(usize, f32, bool)> {
    let responses = form.frame(events);
    let fields = form.values.len();
    responses
        .iter()
        .take(fields)
        .enumerate()
        .filter_map(|(i, r)| {
            r.as_ref()
                .filter(|r| r.submitted)
                .map(|r| (i, form.values[i], r.blurred))
        })
        .collect()
}

/// A host waits for a draft to be gone before it saves or closes: once the user or the
/// host leaves an interrupted draft that leaving would commit, it is handed over, as
/// unconfirmed and once.
#[test]
fn an_interrupted_draft_that_is_left_is_handed_over_as_a_blur() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let blur_no_tab = NumberCommit {
        on_tab: false,
        on_blur: true,
    };
    for commit in [BOTH, BLUR, blur_no_tab] {
        for how in [
            Interruption::WindowLost,
            Interruption::Disabled,
            Interruption::Hidden,
            Interruption::Modal,
            Interruption::Popup,
        ] {
            for leave in ["host", "click"] {
                let mut form = Form::new(&ctx, &[commit]);
                form.open(0)?;
                drop(form.frame(&[typed("5")]));
                let mut first = Vec::new();
                match how {
                    Interruption::Disabled => form.set_all(false, false),
                    Interruption::Hidden => form.set_all(true, true),
                    Interruption::WindowLost => first.push(Event::Focused { focused: false }),
                    Interruption::Modal => form.set_modal(true),
                    Interruption::Popup => {
                        form.popup = true;
                        form.gui.set_open(Id::new("popup"), true);
                    }
                }
                let mut seen = reports(&mut form, &first);
                form.set_all(true, false);
                form.set_modal(false);
                form.popup = false;
                if how == Interruption::WindowLost {
                    seen.extend(reports(&mut form, &[Event::Focused { focused: true }]));
                }
                seen.extend(reports(&mut form, &[]));
                if leave == "host" {
                    form.gui.set_focus(None);
                } else {
                    let away = Vec2::new(390.0, 290.0);
                    seen.extend(reports(&mut form, &[press(away)]));
                    seen.extend(reports(&mut form, &[release(away)]));
                }
                for _ in 0..4 {
                    seen.extend(reports(&mut form, &[]));
                }
                anyhow::ensure!(
                    seen == [(0, 5.0, true)] && form.gui.string(form.ids[0].with("edit")).is_none(),
                    "{commit:?} {how:?} {leave}: {seen:?}"
                );
            }
        }
    }
    Ok(())
}

/// An Enter or a Tab from before an interruption never commits as itself.
#[test]
fn a_tab_from_before_an_interruption_is_not_a_confirmation() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for commit in [BOTH, BLUR_ONLY_WITH_ENTER_TAB] {
        let mut form = Form::new(&ctx, &[commit, commit]);
        form.open(0)?;
        drop(form.frame(&[typed("5")]));
        let mut seen = reports(
            &mut form,
            &[key(Key::Tab), Event::Focused { focused: false }],
        );
        seen.extend(reports(&mut form, &[]));
        seen.extend(reports(&mut form, &[Event::Focused { focused: true }]));
        for _ in 0..3 {
            seen.extend(reports(&mut form, &[]));
        }
        let want: &[(usize, f32, bool)] = if commit.on_blur {
            &[(0, 5.0, true)]
        } else {
            &[]
        };
        anyhow::ensure!(seen == want, "{commit:?}: {seen:?}");
    }
    Ok(())
}

#[test]
fn what_was_typed_behind_a_tab_is_lost_with_the_window_in_the_same_frame() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    let lost = Event::Focused { focused: false };
    let mut seen = reports(
        &mut form,
        &[key(Key::Tab), typed("5"), key(Key::Enter), lost],
    );
    seen.extend(reports(&mut form, &[Event::Focused { focused: true }]));
    for _ in 0..3 {
        seen.extend(reports(&mut form, &[]));
    }
    anyhow::ensure!(
        seen.is_empty() && form.values == [1.0, 1.0],
        "{seen:?} {:?}",
        form.values
    );
    Ok(())
}

/// A form whose second field holds the draft "9", with the focus on the first.
fn two_drafts(ctx: &WgpuContext) -> anyhow::Result<(Form, Vec2, Vec2)> {
    let mut form = Form::new(ctx, &[ENTER_ONLY, ENTER_ONLY]);
    let (a, b) = (form.center(0)?, form.center(1)?);
    form.open(1)?;
    drop(form.frame(&[typed("9")]));
    form.open(0)?;
    Ok((form, a, b))
}

#[test]
fn keys_typed_before_a_click_stay_with_the_field_that_had_them() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    // Typed, then clicked away, in one frame: the clicked draft is untouched.
    let (mut form, _, b) = two_drafts(&ctx)?;
    drop(form.frame(&[typed("5"), press(b), release(b)]));
    drop(form.frame(&[]));
    let seen = reports(&mut form, &[key(Key::Enter)]);
    anyhow::ensure!(seen == [(1, 9.0, false)], "{seen:?}");

    // Enter, then clicked away: the Enter is the first field's alone.
    let (mut form, _, b) = two_drafts(&ctx)?;
    drop(form.frame(&[typed("7")]));
    let mut seen = reports(&mut form, &[key(Key::Enter), press(b), release(b)]);
    for _ in 0..3 {
        seen.extend(reports(&mut form, &[]));
    }
    anyhow::ensure!(
        seen == [(0, 7.0, false)] && form.values == [7.0, 1.0],
        "{seen:?} {:?}",
        form.values
    );

    // The same towards a field built before the one that had the keys.
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    let a = form.center(0)?;
    form.open(1)?;
    drop(form.frame(&[typed("x"), press(a), release(a)]));
    drop(form.frame(&[]));
    anyhow::ensure!(form.text == "x", "{:?}", form.text);

    // A click on the field itself comes after what was typed: the caret is not moved
    // under it.
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.text = "abc".into();
    form.open(1)?;
    drop(form.frame(&[key(Key::End)]));
    let rect = form.frame(&[])[1]
        .as_ref()
        .map(|r| r.response.rect)
        .ok_or_else(|| anyhow::anyhow!("no field"))?;
    let start = Vec2::new(rect.min.x + 5.0, rect.center().y);
    let end = Vec2::new(rect.max.x - 5.0, rect.center().y);
    for _ in 0..40 {
        drop(form.frame(&[]));
    }
    drop(form.frame(&[typed("d"), press(start), release(start)]));
    drop(form.frame(&[typed("0")]));
    anyhow::ensure!(form.text == "0abcd", "{:?}", form.text);
    for _ in 0..40 {
        drop(form.frame(&[]));
    }
    drop(form.frame(&[key(Key::End)]));
    drop(form.frame(&[typed("e"), press(end), release(end)]));
    drop(form.frame(&[typed("1")]));
    anyhow::ensure!(form.text == "0abcde1", "{:?}", form.text);
    Ok(())
}

#[test]
fn what_a_click_overrides_reaches_no_field() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for split in [false, true] {
        let (mut form, _, b) = two_drafts(&ctx)?;
        let click = [typed("5"), press(b), release(b)];
        if split {
            drop(form.frame(&[key(Key::Tab)]));
            drop(form.frame(&click));
        } else {
            let mut events = vec![key(Key::Tab)];
            events.extend(click);
            drop(form.frame(&events));
        }
        for _ in 0..3 {
            drop(form.frame(&[]));
        }
        let drafts: Vec<_> = form
            .ids
            .iter()
            .map(|id| form.gui.string(id.with("edit")).cloned())
            .collect();
        anyhow::ensure!(
            drafts[1].as_deref() == Some("9") && drafts[0].as_deref().is_none_or(|d| d == "1.0"),
            "split {split}: {drafts:?}"
        );
        anyhow::ensure!(form.text.is_empty(), "split {split}: {:?}", form.text);
    }
    Ok(())
}

#[test]
fn a_focus_set_while_building_does_not_take_this_frames_keys() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let (a, b) = (Id::new("a"), Id::new("b"));
    let (mut left, mut right) = (String::new(), String::new());
    let size = Vec2::new(80.0, 22.0);
    gui.set_focus(Some(a));
    gui.begin_frame(&[typed("x"), key(Key::Enter)], 400, 300, 0.016);
    let mut ui = gui.root();
    anyhow::ensure!(ui.text_input_sized(a, &mut left, size).submitted);
    ui.gui().set_focus(Some(b));
    anyhow::ensure!(!ui.text_input_sized(b, &mut right, size).submitted);
    anyhow::ensure!(left == "x" && right.is_empty(), "{left:?} {right:?}");
    Ok(())
}

#[test]
fn a_number_in_an_unfocused_window_can_be_dragged() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BOTH]);
    let from = form.center(0)?;
    drop(form.frame(&[Event::Focused { focused: false }]));
    drop(form.frame(&[]));
    drop(form.frame(&[press(from)]));
    drop(form.frame(&[motion(from + Vec2::new(50.0, 0.0))]));
    anyhow::ensure!(form.values == [6.0], "{:?}", form.values);
    Ok(())
}

#[test]
fn a_focused_field_that_takes_no_input_leaves_the_keyboard_alone() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for field in [0, 1] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY]);
        form.open(field)?;
        anyhow::ensure!(form.gui.wants_keyboard(), "{field}: open");
        form.set_all(false, false);
        for lasting in [1, 200] {
            for _ in 0..lasting {
                drop(form.frame(&[]));
            }
            anyhow::ensure!(!form.gui.wants_keyboard(), "{field}: disabled {lasting}");
        }
        form.set_all(true, false);
        drop(form.frame(&[]));
        anyhow::ensure!(
            form.gui.wants_keyboard() == (field == 1),
            "{field}: enabled again after the draft is gone"
        );
    }
    // The Escape that discards a disabled draft is the field's, not also a shortcut.
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(0)?;
    form.set_all(false, false);
    drop(form.frame(&[key(Key::Escape)]));
    anyhow::ensure!(form.gui.wants_keyboard());
    Ok(())
}

#[test]
fn a_number_field_reports_that_tab_opened_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BOTH, BOTH]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab)]));
    form.gui.begin_frame(&[], 400, 300, 0.016);
    let ids = form.ids.clone();
    anyhow::ensure!(form.gui.number_field_opened_by_tab(ids[1]));
    anyhow::ensure!(!form.gui.number_field_opened_by_tab(ids[0]));
    Ok(())
}

#[test]
fn asking_for_the_focus_a_field_has_keeps_the_tab_on_its_way() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab)]));
    form.gui.request_focus(form.ids[0].with("edit"));
    drop(form.frame(&[]));
    anyhow::ensure!(form.gui.has_focus(form.ids[1].with("edit")));
    Ok(())
}

/// A field hidden for longer than its bookkeeping lasts still has its draft held.
#[test]
fn a_draft_hidden_for_long_is_not_confirmed_by_the_next_tab() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BLUR_ONLY_WITH_ENTER_TAB, BOTH]);
    form.open(0)?;
    drop(form.frame(&[typed("5")]));
    form.hidden[0] = true;
    for _ in 0..200 {
        drop(form.frame(&[]));
    }
    form.hidden[0] = false;
    drop(form.frame(&[]));
    drop(form.frame(&[]));
    let mut seen = reports(&mut form, &[key(Key::Tab)]);
    for _ in 0..3 {
        seen.extend(reports(&mut form, &[]));
    }
    anyhow::ensure!(seen.is_empty() && form.values[0] == 1.0, "{seen:?}");
    Ok(())
}

#[test]
fn an_enter_typed_under_a_cover_does_not_act_when_the_same_frame_clicks_it_away(
) -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for drawn in [false, true] {
        let mut form = Form::new(&ctx, &[ENTER_ONLY]);
        form.open(0)?;
        drop(form.frame(&[typed("5")]));
        form.popup = true;
        form.gui.set_open(Id::new("popup"), true);
        if drawn {
            drop(form.frame(&[]));
        }
        let away = Vec2::new(390.0, 290.0);
        // Still open as this frame begins: the click in it closes it.
        let mut seen = reports(&mut form, &[key(Key::Enter), press(away), release(away)]);
        form.popup = false;
        for _ in 0..3 {
            seen.extend(reports(&mut form, &[]));
        }
        anyhow::ensure!(
            seen.is_empty() && form.values[0] == 1.0,
            "{drawn}: {seen:?}"
        );
    }
    Ok(())
}

#[test]
fn the_shown_text_typed_again_before_a_click_away_is_still_an_entry() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[BOTH]);
    form.open(0)?;
    let away = Vec2::new(390.0, 290.0);
    let seen = reports(&mut form, &[typed("1.0"), press(away), release(away)]);
    anyhow::ensure!(seen == [(0, 1.0, true)], "{seen:?}");
    Ok(())
}

#[test]
fn a_click_inside_a_popup_keeps_what_was_typed_there() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.popup = true;
    form.gui.set_open(Id::new("popup"), true);
    drop(form.frame(&[]));
    form.gui.set_focus(Some(Id::new("top text")));
    drop(form.frame(&[]));
    let inside = Vec2::new(205.0, 195.0);
    drop(form.frame(&[typed("a"), press(inside), release(inside)]));
    anyhow::ensure!(form.top_text == "a", "{:?}", form.top_text);
    Ok(())
}

#[test]
fn what_is_typed_between_two_clicks_reaches_no_field() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    let (number, text) = (form.center(0)?, form.center(1)?);
    form.open(1)?;
    drop(form.frame(&[
        press(number),
        release(number),
        typed("7"),
        press(text),
        release(text),
    ]));
    drop(form.frame(&[]));
    anyhow::ensure!(form.text.is_empty(), "{:?}", form.text);
    Ok(())
}

#[test]
fn a_queued_field_gets_nothing_from_the_frame_the_window_is_lost_in() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY, ENTER_ONLY, ENTER_ONLY]);
    form.open(0)?;
    drop(form.frame(&[key(Key::Tab), key(Key::Tab)]));
    drop(form.frame(&[typed("5"), Event::Focused { focused: false }]));
    for _ in 0..3 {
        drop(form.frame(&[]));
    }
    let draft = form.gui.string(form.ids[2].with("edit")).cloned();
    anyhow::ensure!(draft.as_deref() != Some("5"), "{draft:?}");
    Ok(())
}

/// The mark left by a disabled field does not outlast its frame.
#[test]
fn a_focus_of_the_applications_own_claims_the_keyboard_after_a_disabled_field() -> anyhow::Result<()>
{
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[ENTER_ONLY]);
    form.open(1)?;
    form.set_all(false, false);
    drop(form.frame(&[]));
    anyhow::ensure!(!form.gui.wants_keyboard());
    form.set_all(true, false);
    form.gui.set_focus(Some(Id::new("viewport")));
    drop(form.frame(&[]));
    anyhow::ensure!(form.gui.wants_keyboard());
    Ok(())
}

#[test]
fn an_escape_typed_before_a_click_leaves_the_clicked_draft() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let (mut form, _, b) = two_drafts(&ctx)?;
    drop(form.frame(&[key(Key::Escape), press(b), release(b)]));
    let draft = form.gui.string(form.ids[1].with("edit")).cloned();
    anyhow::ensure!(draft.as_deref() == Some("9"), "{draft:?}");
    Ok(())
}

/// Tab leaves the draft of a default number field uncommitted, whatever interrupts the
/// field around the key: a later frame must not take it for a plain loss of focus.
#[test]
fn a_tab_never_becomes_a_commit_through_an_interruption() -> anyhow::Result<()> {
    const HOWS: [&str; 8] = [
        "disabled",
        "all disabled",
        "hidden",
        "all hidden",
        "modal",
        "window lost",
        "popup",
        "popup flag",
    ];
    const TAB_AT: usize = 3;
    let ctx = WgpuContext::new_blocking(None)?;
    let mut failed = Vec::new();
    for how in HOWS {
        for shift in [false, true] {
            // The frame the interruption starts in, from three before the Tab to three after.
            for start in 0..=TAB_AT + 3 {
                let default = NumberCommit::default();
                let mut form = Form::new(&ctx, &[default, default]);
                form.open(0)?;
                drop(form.frame(&[typed("90")]));
                let mut committed = false;
                // Whether the field had lost the focus to the interruption before the Tab.
                let mut gone_before = false;
                for t in 0..16 {
                    let mut events = Vec::new();
                    if t == start || t == start + 4 {
                        let on = t == start;
                        match how {
                            "disabled" => form.enabled[0] = !on,
                            "all disabled" => form.set_all(!on, false),
                            "hidden" => form.hidden[0] = on,
                            "all hidden" => form.set_all(true, on),
                            "modal" => form.set_modal(on),
                            "window lost" => events.push(Event::Focused { focused: !on }),
                            "popup" => form.popup = on,
                            _ => form.gui.set_open(Id::new("undrawn popup"), on),
                        }
                    }
                    if t == TAB_AT {
                        gone_before = committed;
                        events.push(Event::KeyPress {
                            key: Key::Tab,
                            modifiers: Modifiers {
                                shift,
                                ..Modifiers::default()
                            },
                            handled: false,
                        });
                    }
                    let out = form.frame(&events);
                    committed |= out[0]
                        .as_ref()
                        .is_some_and(|r| r.submitted || r.blurred || r.changed);
                }
                if committed && !gone_before {
                    let offset = start as i32 - TAB_AT as i32;
                    let key = if shift { "Shift+Tab" } else { "Tab" };
                    failed.push(format!("{how} {key} {offset:+}"));
                }
            }
        }
    }
    anyhow::ensure!(
        failed.is_empty(),
        "{} committed: {}",
        failed.len(),
        failed.join("; ")
    );
    Ok(())
}

/// Keys a field consumes on its way out still count as the GUI's keyboard input.
#[test]
fn keys_before_a_click_away_still_claim_the_keyboard() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut form = Form::new(&ctx, &[]);
    form.open(0)?;
    let away = Vec2::new(390.0, 290.0);
    drop(form.frame(&[typed("a"), press(away), release(away)]));
    anyhow::ensure!(form.text == "a", "{}", form.text);
    anyhow::ensure!(form.gui.wants_keyboard());
    Ok(())
}

/// The Tab note belongs to the draft that was tabbed away from, and to nothing else.
#[test]
fn a_tab_note_holds_only_the_draft_it_left() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let commit = NumberCommit::default();
    let away = Vec2::new(390.0, 290.0);
    let click_away = |form: &mut Form| {
        drop(form.frame(&[press(away), release(away)]));
        drop(form.frame(&[]));
    };
    let shift_tab = Event::KeyPress {
        key: Key::Tab,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        handled: false,
    };

    // A Tab with nowhere else to go leaves nothing.
    let mut form = Form::new(&ctx, &[commit]);
    form.hidden[1] = true;
    form.open(0)?;
    drop(form.frame(&[typed("5")]));
    drop(form.frame(&[key(Key::Tab)]));
    drop(form.frame(&[]));
    click_away(&mut form);
    anyhow::ensure!(form.values[0] == 5.0, "nowhere to go: {:?}", form.values);

    // Nor does a Tab from a field that had no draft: it keeps the focus after a long
    // spell disabled has dropped its draft.
    let mut form = Form::new(&ctx, &[commit, commit]);
    form.open(0)?;
    form.enabled[0] = false;
    for _ in 0..80 {
        drop(form.frame(&[]));
    }
    form.enabled[0] = true;
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Tab)]));
    drop(form.frame(&[]));
    form.open(0)?;
    drop(form.frame(&[typed("5")]));
    click_away(&mut form);
    anyhow::ensure!(form.values[0] == 5.0, "no draft: {:?}", form.values);

    // Escape ends the draft that a Tab left; the next one commits as usual.
    let mut form = Form::new(&ctx, &[commit, commit]);
    form.hidden[2] = true;
    form.open(0)?;
    drop(form.frame(&[typed("5")]));
    drop(form.frame(&[key(Key::Tab)]));
    drop(form.frame(&[]));
    drop(form.frame(&[shift_tab]));
    drop(form.frame(&[]));
    drop(form.frame(&[key(Key::Escape)]));
    drop(form.frame(&[]));
    form.open(0)?;
    drop(form.frame(&[typed("7")]));
    click_away(&mut form);
    anyhow::ensure!(form.values[0] == 7.0, "after Escape: {:?}", form.values);
    Ok(())
}
