//! Menu sizing, number entry, Tab navigation and overflowing dock tabs.

use glam::Vec2;

use super::{Gui, NumberCommit, NumberReject, Range, TextResponse, TextStyle};
use crate::{
    window::event::{Event, Key, Modifiers, MouseButton},
    WgpuContext,
};

fn gui() -> anyhow::Result<Gui> {
    let ctx = WgpuContext::new_blocking(None)?;
    Ok(Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm))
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

fn key(key: Key, shift: bool) -> Event {
    Event::KeyPress {
        key,
        modifiers: Modifiers {
            shift,
            ..Modifiers::default()
        },
        handled: false,
    }
}

fn typed(text: &str) -> Event {
    Event::Text { text: text.into() }
}

/// Three 80x22 number fields, the middle one optionally disabled.
struct Fields {
    gui: Gui,
    values: [f32; 3],
    commit: NumberCommit,
    disable_middle: bool,
}

impl Fields {
    fn new() -> anyhow::Result<Self> {
        let mut this = Self {
            gui: gui()?,
            values: [0.0, 1.0, 2.0],
            commit: NumberCommit::default(),
            disable_middle: false,
        };
        this.frame(&[]);
        Ok(this)
    }

    fn frame(&mut self, events: &[Event]) -> Vec<TextResponse> {
        self.gui.begin_frame(events, 400, 200, 0.016);
        let mut ui = self.gui.root();
        let mut out = Vec::new();
        for (i, value) in self.values.iter_mut().enumerate() {
            ui.set_enabled(!(self.disable_middle && i == 1));
            out.push(ui.drag_value_edit_with(value, 0.1, Range::new(-10.0, 10.0), 3, self.commit));
        }
        out
    }

    /// One frame for the events and one for focus to settle.
    fn send(&mut self, events: &[Event]) -> Vec<TextResponse> {
        let first = self.frame(events);
        self.frame(&[]);
        first
    }

    fn center(&mut self, field: usize) -> Vec2 {
        self.frame(&[])[field].response.rect.center()
    }

    fn double_click(&mut self, field: usize) {
        let at = self.center(field);
        self.frame(&[press(at), release(at)]);
        self.frame(&[press(at)]);
        self.frame(&[release(at)]);
        self.frame(&[]);
    }

    fn click_outside(&mut self) {
        let at = Vec2::new(380.0, 180.0);
        self.send(&[press(at), release(at)]);
    }
}

#[test]
fn typing_replaces_the_whole_number() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(0);
    f.send(&[typed("5")]);
    let out = f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(out[0].submitted, "Enter did not commit");
    anyhow::ensure!(
        f.values[0] == 5.0,
        "typed text was appended: {}",
        f.values[0]
    );
    Ok(())
}

#[test]
fn escape_returns_to_the_value() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(1);
    f.send(&[typed("7")]);
    f.send(&[key(Key::Escape, false)]);
    f.click_outside();
    anyhow::ensure!(f.values[1] == 1.0, "Escape kept {}", f.values[1]);
    Ok(())
}

#[test]
fn tab_alone_never_commits_and_keeps_the_draft() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(0);
    f.send(&[typed("5")]);
    f.send(&[key(Key::Tab, false)]);
    anyhow::ensure!(f.values[0] == 0.0, "Tab committed {}", f.values[0]);
    // The next field is open with its value selected.
    f.send(&[typed("6")]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values == [0.0, 6.0, 2.0], "{:?}", f.values);
    // Neither a click elsewhere nor a click on the draft commits it.
    f.click_outside();
    let at = f.center(0);
    f.send(&[press(at), release(at)]);
    f.click_outside();
    anyhow::ensure!(f.values[0] == 0.0, "a click committed {}", f.values[0]);
    // Enter does, and the draft was still there.
    f.send(&[press(at), release(at)]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values[0] == 5.0, "the draft was lost: {}", f.values[0]);
    Ok(())
}

#[test]
fn tab_and_shift_tab_walk_enabled_fields() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.disable_middle = true;
    f.commit.on_tab = true;
    f.frame(&[]);
    // From nowhere to the first, over the disabled one to the third, and back.
    for (value, shift) in [("3", false), ("5", false), ("4", true)] {
        f.send(&[key(Key::Tab, shift)]);
        f.send(&[typed(value)]);
    }
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values == [4.0, 1.0, 5.0], "{:?}", f.values);
    Ok(())
}

#[test]
fn opted_in_tab_commits_and_moves() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.commit.on_tab = true;
    f.double_click(0);
    f.send(&[typed("5")]);
    let out = f.send(&[key(Key::Tab, false)]);
    anyhow::ensure!(out[0].submitted && f.values[0] == 5.0, "{:?}", f.values);
    // Text typed in the same frame as Tab belongs to the next field.
    f.frame(&[key(Key::Tab, false), typed("8")]);
    f.frame(&[]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values == [5.0, 1.0, 8.0], "{:?}", f.values);
    Ok(())
}

#[test]
fn an_untouched_field_is_never_rewritten() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.values[0] = 0.123_456;
    f.commit.on_tab = true;
    f.double_click(0);
    f.send(&[key(Key::Tab, false)]);
    f.send(&[key(Key::Tab, false)]);
    f.double_click(0);
    f.click_outside();
    f.double_click(0);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values == [0.123_456, 1.0, 2.0], "{:?}", f.values);
    Ok(())
}

#[test]
fn a_retyped_number_is_applied_even_if_the_value_moved_meanwhile() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(0);
    // Live feedback moves the value while the operator types what was shown before.
    f.values[0] = 0.5;
    f.send(&[typed("0.000")]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(
        f.values[0] == 0.0,
        "the typed number was dropped: {}",
        f.values[0]
    );
    Ok(())
}

#[test]
fn invalid_text_reports_why_and_holds_tab() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    for (text, reason) in [
        ("x", NumberReject::NotANumber),
        ("inf", NumberReject::NotFinite),
    ] {
        f.double_click(0);
        f.send(&[typed(text)]);
        let out = f.send(&[key(Key::Tab, false)]);
        anyhow::ensure!(out[0].rejected == Some(reason), "{:?}", out[0].rejected);
        // Focus stayed: Enter is still answered by this field.
        let out = f.send(&[key(Key::Enter, false)]);
        anyhow::ensure!(out[0].rejected == Some(reason) && !out[0].submitted);
        f.send(&[key(Key::Escape, false)]);
    }
    anyhow::ensure!(f.values == [0.0, 1.0, 2.0], "{:?}", f.values);
    Ok(())
}

#[test]
fn a_blur_commit_can_be_turned_off() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.commit.on_blur = false;
    f.double_click(0);
    f.send(&[typed("5")]);
    f.click_outside();
    anyhow::ensure!(f.values[0] == 0.0, "a click committed {}", f.values[0]);
    Ok(())
}

/// Returns, per row, whether it was activated.
fn menu_frame(gui: &mut Gui, events: &[Event], width: u32, lead: f32) -> (bool, Vec2) {
    gui.begin_frame(events, width, 400, 0.016);
    let mut clicked = false;
    let mut title = Vec2::ZERO;
    gui.root().menu_bar(|ui| {
        ui.add_space(lead);
        title = ui.cursor() + Vec2::new(10.0, 12.0);
        ui.menu("View", |menu| {
            clicked |= menu.item_shortcut(
                "Reset the whole panel layout to its default",
                "Ctrl+Shift+Alt+R",
            );
        });
    });
    (clicked, title)
}

fn open_menu_and_click(width: u32, lead: f32, x: impl Fn(Vec2) -> f32) -> anyhow::Result<bool> {
    let mut gui = gui()?;
    let (_, title) = menu_frame(&mut gui, &[], width, lead);
    menu_frame(&mut gui, &[press(title)], width, lead);
    menu_frame(&mut gui, &[release(title)], width, lead);
    menu_frame(&mut gui, &[], width, lead);
    let at = Vec2::new(x(title), gui.style().menu_height + 12.0);
    menu_frame(&mut gui, &[press(at)], width, lead);
    Ok(menu_frame(&mut gui, &[release(at)], width, lead).0)
}

#[test]
fn a_menu_is_as_wide_as_its_longest_row() -> anyhow::Result<()> {
    anyhow::ensure!(
        open_menu_and_click(1000, 0.0, |_| 300.0)?,
        "the row stops before x=300"
    );
    Ok(())
}

#[test]
fn a_wide_menu_stays_inside_the_window() -> anyhow::Result<()> {
    // Opened near the right edge, it extends to the left of its title.
    anyhow::ensure!(
        open_menu_and_click(600, 500.0, |_| 300.0)?,
        "the menu was not moved left"
    );
    Ok(())
}

/// A family without a semi-bold face must not push headings into another font, whose
/// space (in one case an emoji font's) is several times as wide.
#[test]
fn a_missing_weight_keeps_the_word_gap() -> anyhow::Result<()> {
    let mut gui = gui()?;
    gui.text_renderer()
        .set_family_names("sard-no-such-family", "sard-no-such-mono");
    let size = 20.0;
    let mut gap = |style| {
        gui.measure_styled("a a", size, style).x - 2.0 * gui.measure_styled("a", size, style).x
    };
    let regular = gap(TextStyle::NORMAL);
    let semibold = gap(TextStyle::SEMIBOLD);
    anyhow::ensure!(
        semibold < regular + 0.2 * size,
        "semi-bold gap {semibold}, regular {regular}"
    );
    Ok(())
}
