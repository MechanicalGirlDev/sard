//! Menu sizing, number entry, Tab navigation and overflowing dock tabs.

use glam::Vec2;

use super::{
    DockNode, DockPanels, DockResponse, DockTree, Gui, NumberCommit, NumberReject, Range,
    TextResponse, TextStyle, Ui,
};
use crate::{
    window::event::{Event, Key, Modifiers, MouseButton},
    WgpuContext,
};

fn gui() -> anyhow::Result<Gui> {
    let ctx = WgpuContext::new_blocking(None)?;
    Ok(Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm))
}

fn moved(at: Vec2) -> Event {
    Event::MouseMotion {
        delta: (0.0, 0.0),
        position: (at.x, at.y),
        modifiers: Modifiers::default(),
        handled: false,
    }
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
    disabled: bool,
    hidden: bool,
}

impl Fields {
    fn new() -> anyhow::Result<Self> {
        let mut this = Self {
            gui: gui()?,
            values: [0.0, 1.0, 2.0],
            commit: NumberCommit::default(),
            disable_middle: false,
            disabled: false,
            hidden: false,
        };
        this.frame(&[]);
        Ok(this)
    }

    fn frame(&mut self, events: &[Event]) -> Vec<TextResponse> {
        self.gui.begin_frame(events, 400, 200, 0.016);
        let mut ui = self.gui.root();
        let mut out = Vec::new();
        for (i, value) in self.values.iter_mut().enumerate() {
            if self.hidden {
                break;
            }
            ui.set_enabled(!(self.disabled || self.disable_middle && i == 1));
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
    // Disabled for good, not only while an edit is applied.
    for _ in 0..80 {
        f.frame(&[]);
    }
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

/// A host applying an edit disables everything for a few frames.
fn paused(f: &mut Fields, events: &[Event]) {
    f.disabled = true;
    f.frame(events);
    f.frame(&[]);
}

#[test]
fn a_short_disabled_spell_keeps_what_is_typed() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.commit = NumberCommit {
        on_tab: true,
        on_blur: false,
    };
    f.double_click(0);
    f.send(&[typed("5")]);
    f.frame(&[key(Key::Tab, false)]);
    // Disabled from the frame Tab arrives at the next field, while the user goes on.
    paused(&mut f, &[typed("6")]);
    f.disabled = false;
    f.send(&[]);
    f.send(&[key(Key::Tab, false)]);
    anyhow::ensure!(f.values == [5.0, 6.0, 2.0], "{:?}", f.values);
    // The order of Tab also survives the spell.
    paused(&mut f, &[typed("7")]);
    f.disabled = false;
    f.send(&[]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values == [5.0, 6.0, 7.0], "{:?}", f.values);
    Ok(())
}

#[test]
fn enter_during_a_short_disabled_spell_applies_afterwards() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(0);
    f.send(&[typed("5")]);
    paused(&mut f, &[key(Key::Enter, false)]);
    anyhow::ensure!(f.values[0] == 0.0, "applied while disabled");
    f.disabled = false;
    f.send(&[]);
    anyhow::ensure!(f.values[0] == 5.0, "{:?}", f.values);
    Ok(())
}

/// Leave the fields disabled or not drawn for longer than the grace period.
fn away(f: &mut Fields, hidden: bool) {
    f.disabled = !hidden;
    f.hidden = hidden;
    for _ in 0..80 {
        f.frame(&[]);
    }
    f.disabled = false;
    f.hidden = false;
    f.frame(&[]);
}

/// Enter on the first field, then a click elsewhere: whatever is left gets applied.
fn press_enter_on_first(f: &mut Fields) {
    let at = f.center(0);
    f.send(&[press(at), release(at)]);
    f.send(&[key(Key::Enter, false)]);
    f.click_outside();
}

#[test]
fn a_draft_does_not_outlive_a_long_disabled_spell() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.double_click(0);
    f.send(&[typed("5")]);
    f.send(&[key(Key::Tab, false)]);
    away(&mut f, false);
    press_enter_on_first(&mut f);
    anyhow::ensure!(f.values[0] == 0.0, "{:?}", f.values);
    Ok(())
}

#[test]
fn only_an_enter_only_draft_survives_being_hidden() -> anyhow::Result<()> {
    for on_blur in [true, false] {
        let mut f = Fields::new()?;
        f.commit.on_blur = on_blur;
        f.double_click(0);
        f.send(&[typed("5")]);
        away(&mut f, true);
        anyhow::ensure!(f.values[0] == 0.0, "coming back applied it");
        press_enter_on_first(&mut f);
        let expected = if on_blur { 0.0 } else { 5.0 };
        anyhow::ensure!(f.values[0] == expected, "on_blur {on_blur}: {:?}", f.values);
    }
    Ok(())
}

#[test]
fn an_enter_only_field_drafts_a_drag_until_enter() -> anyhow::Result<()> {
    let mut f = Fields::new()?;
    f.commit = NumberCommit {
        on_tab: false,
        on_blur: false,
    };
    let from = f.center(0);
    let to = Vec2::new(from.x + 30.0, from.y);
    f.send(&[press(from)]);
    f.send(&[moved(to)]);
    anyhow::ensure!(f.values[0] == 0.0, "sent while dragging: {:?}", f.values);
    f.send(&[release(to)]);
    anyhow::ensure!(f.values[0] == 0.0, "sent on release: {:?}", f.values);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(f.values[0] != 0.0, "Enter did not apply the dragged value");

    // A drag left alone is never applied by a click elsewhere.
    let before = f.values[1];
    let from = f.center(1);
    let to = Vec2::new(from.x + 30.0, from.y);
    f.send(&[press(from)]);
    f.send(&[moved(to)]);
    f.send(&[release(to)]);
    f.click_outside();
    anyhow::ensure!(f.values[1] == before, "{:?}", f.values);
    f.send(&[key(Key::Escape, false)]);
    let at = f.center(1);
    f.send(&[press(at), release(at)]);
    f.send(&[key(Key::Enter, false)]);
    anyhow::ensure!(
        f.values[1] == before,
        "Escape kept the draft: {:?}",
        f.values
    );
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

struct Panels;

impl DockPanels for Panels {
    fn title(&self, panel: &str) -> String {
        format!("Panel {panel}")
    }

    fn show(&mut self, _panel: &str, _ui: &mut Ui<'_>) {}
}

const NAMES: [&str; 6] = ["one", "two", "three", "four", "five", "six"];
const WIDTH: f32 = 220.0;

fn dock_frame(gui: &mut Gui, tree: &mut DockTree, events: &[Event]) -> DockResponse {
    gui.begin_frame(events, WIDTH as u32, 300, 0.016);
    gui.root().dock(tree, &mut Panels)
}

fn tab_shown(response: &DockResponse, name: &str) -> bool {
    response
        .tabs
        .iter()
        .any(|(n, r)| n == name && r.width() > 30.0 && r.max.x <= WIDTH)
}

#[test]
fn the_selected_tab_of_a_narrow_group_is_shown() -> anyhow::Result<()> {
    let mut gui = gui()?;
    let mut tree = DockTree::new(DockNode::tabs(NAMES.map(String::from).to_vec()));
    let id = tree
        .tabs_of("six")
        .ok_or_else(|| anyhow::anyhow!("group"))?;
    tree.activate("six");
    dock_frame(&mut gui, &mut tree, &[]);
    let response = dock_frame(&mut gui, &mut tree, &[]);
    anyhow::ensure!(tab_shown(&response, "six"), "{:?}", response.tabs);
    anyhow::ensure!(!tab_shown(&response, "one"));

    // The wheel reaches the other tabs while the selected one stays.
    let wheel = Event::MouseWheel {
        delta: (0.0, 2000.0),
        position: (20.0, 10.0),
        modifiers: Modifiers::default(),
        handled: false,
    };
    let response = dock_frame(&mut gui, &mut tree, &[wheel]);
    anyhow::ensure!(tab_shown(&response, "one"), "{:?}", response.tabs);
    anyhow::ensure!(tab_shown(&response, "six"), "{:?}", response.tabs);
    anyhow::ensure!(tree.active_of(id).as_deref() == Some("six"));

    // The button at the end lists every tab; pick the third.
    let button = Vec2::new(WIDTH - 8.0, 10.0);
    dock_frame(&mut gui, &mut tree, &[press(button)]);
    dock_frame(&mut gui, &mut tree, &[release(button)]);
    dock_frame(&mut gui, &mut tree, &[]);
    let row = gui.style().row_height;
    let third = Vec2::new(WIDTH - 100.0, gui.style().tab_height + 3.0 + row * 2.5);
    dock_frame(&mut gui, &mut tree, &[press(third)]);
    dock_frame(&mut gui, &mut tree, &[release(third)]);
    anyhow::ensure!(
        tree.active_of(id).as_deref() == Some("three"),
        "{:?}",
        tree.active_of(id)
    );
    let response = dock_frame(&mut gui, &mut tree, &[]);
    anyhow::ensure!(tab_shown(&response, "three"), "{:?}", response.tabs);
    Ok(())
}

#[test]
fn a_lone_tab_in_a_narrow_group_keeps_the_whole_strip() -> anyhow::Result<()> {
    let mut gui = gui()?;
    let groups = NAMES.map(|name| DockNode::tabs(vec![name.to_owned()]));
    let mut tree = DockTree::new(DockNode::split(super::Dir::Horizontal, groups.to_vec()));
    dock_frame(&mut gui, &mut tree, &[]);
    let response = dock_frame(&mut gui, &mut tree, &[]);
    // A press at the right end of the first strip still lands on its tab.
    let (name, tab) = &response.tabs[0];
    let end = Vec2::new(tab.max.x - 1.0, tab.center().y);
    anyhow::ensure!(name == "one" && tab.width() >= 35.0, "{:?}", response.tabs);
    dock_frame(&mut gui, &mut tree, &[press(end)]);
    dock_frame(&mut gui, &mut tree, &[release(end)]);
    anyhow::ensure!(!gui.any_popup_open(), "a list opened for one tab");
    Ok(())
}
