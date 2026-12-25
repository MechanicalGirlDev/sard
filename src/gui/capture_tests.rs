//! A pointer capture ends with the widget's availability, whatever the widget.

use glam::Vec2;

use super::{
    DockNode, DockPanels, DockTree, Gui, Id, ModalPolicy, NumberCommit, Range, Rect, ScrollState,
    Sense, TreeDrag, Ui,
};
use crate::{
    window::event::{Event, Modifiers, MouseButton},
    WgpuContext,
};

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

fn motion(from: Vec2, to: Vec2) -> Event {
    Event::MouseMotion {
        position: to.into(),
        delta: (to - from).into(),
        modifiers: Modifiers::default(),
        handled: false,
    }
}

const ENTER_ONLY: NumberCommit = NumberCommit {
    on_tab: false,
    on_blur: false,
};

const WIDGETS: usize = 4;
const SLIDER: usize = 0;
const DRAG: usize = 1;
const BUTTON: usize = 2;
const REGION: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut {
    Disabled,
    Hidden,
    WindowLost,
    Modal,
    Popup,
}

const CUTS: [Cut; 5] = [
    Cut::Disabled,
    Cut::Hidden,
    Cut::WindowLost,
    Cut::Modal,
    Cut::Popup,
];

/// A slider, a drag number and a button, one below another.
struct Rig {
    gui: Gui,
    slider: f32,
    drag: f32,
    clicked: bool,
    steered: bool,
    dt: f32,
    enabled: [bool; WIDGETS],
    hidden: [bool; WIDGETS],
    popup: bool,
    rects: [Rect; WIDGETS],
    ids: [Id; WIDGETS],
    commit: NumberCommit,
    late_popup: bool,
    /// Whether the number field reported a drag or its release.
    number_live: bool,
}

impl Rig {
    fn new(ctx: &WgpuContext) -> Self {
        let mut rig = Self {
            gui: Gui::new(ctx, wgpu::TextureFormat::Rgba8Unorm),
            slider: 0.0,
            drag: 0.0,
            clicked: false,
            steered: false,
            dt: 0.016,
            enabled: [true; WIDGETS],
            hidden: [false; WIDGETS],
            popup: false,
            rects: [Rect::new(0.0, 0.0, 0.0, 0.0); WIDGETS],
            ids: [Id::new("unset"); WIDGETS],
            commit: NumberCommit::default(),
            late_popup: false,
            number_live: false,
        };
        rig.frame(&[]);
        rig
    }

    fn set_modal(&mut self, open: bool) {
        if open {
            self.gui.open_modal(Id::new("modal"), ModalPolicy::Locked);
        } else {
            self.gui.set_modal(None);
        }
    }

    fn frame(&mut self, events: &[Event]) {
        let popup = Id::new("popup");
        self.gui.set_open(popup, self.popup);
        self.gui.begin_frame(events, 400, 300, self.dt);
        if self.late_popup {
            self.gui.set_open(popup, true);
        }
        self.clicked = false;
        self.steered = false;
        self.number_live = false;
        {
            let mut ui = self.gui.root();
            for i in 0..WIDGETS {
                if self.hidden[i] {
                    let _ = ui.allocate_row(22.0);
                    continue;
                }
                ui.set_enabled(self.enabled[i]);
                ui.set_next_id(("w", i));
                ui.set_next_width(100.0);
                let r = match i {
                    SLIDER => ui.slider(&mut self.slider, Range::new(0.0, 100.0)),
                    DRAG => {
                        let range = Range::new(-100.0, 100.0);
                        let r = ui
                            .drag_value_edit_with(&mut self.drag, 0.1, range, 1, self.commit)
                            .response;
                        self.number_live = r.dragged || r.drag_released;
                        r
                    }
                    REGION => {
                        let id = ui.make_id("pad");
                        let r = ui.allocate_response(Vec2::new(100.0, 22.0), Sense::DRAG, id);
                        self.steered = r.pressed || r.dragged;
                        r
                    }
                    _ => {
                        let r = ui.button("go");
                        self.clicked = r.clicked;
                        r
                    }
                };
                (self.rects[i], self.ids[i]) = (r.rect, r.id);
            }
            ui.set_enabled(true);
            ui.popup(
                popup,
                Rect::new(250.0, 200.0, 10.0, 10.0),
                Vec2::new(60.0, 40.0),
                |_| {},
            );
        }
        let _ = super::modal(
            &mut self.gui,
            Id::new("modal"),
            Vec2::new(100.0, 60.0),
            |_| {},
        );
    }

    fn cut(&mut self, how: Cut, events: &[Event]) {
        let mut first = events.to_vec();
        match how {
            Cut::Disabled => self.enabled = [false; WIDGETS],
            Cut::Hidden => self.hidden = [true; WIDGETS],
            Cut::WindowLost => first.insert(0, Event::Focused { focused: false }),
            Cut::Modal => self.set_modal(true),
            Cut::Popup => self.popup = true,
        }
        self.frame(&first);
    }

    fn restore(&mut self, how: Cut) {
        self.enabled = [true; WIDGETS];
        self.hidden = [false; WIDGETS];
        match how {
            Cut::WindowLost => self.frame(&[Event::Focused { focused: true }]),
            Cut::Modal => self.set_modal(false),
            Cut::Popup => self.popup = false,
            Cut::Disabled | Cut::Hidden => {}
        }
    }

    fn at(&self, widget: usize) -> Vec2 {
        self.rects[widget].center()
    }

    fn values(&self) -> (f32, f32) {
        (self.slider, self.drag)
    }
}

#[test]
fn a_cut_off_capture_is_gone_for_every_widget() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in CUTS {
        for widget in [SLIDER, DRAG, REGION] {
            for released in [false, true] {
                let mut rig = Rig::new(&ctx);
                let from = rig.at(widget);
                rig.frame(&[press(from)]);
                let held = rig.values();
                rig.cut(how, &[]);
                rig.restore(how);
                // The button never came up: it moves, or comes up, on the widget.
                let to = from + Vec2::new(30.0, 0.0);
                let mut events = vec![motion(from, to)];
                if released {
                    events.push(release(to));
                }
                for _ in 0..3 {
                    rig.frame(&events);
                    anyhow::ensure!(
                        rig.values() == held && !rig.clicked && !rig.steered,
                        "{how:?} widget {widget} released {released}: {held:?} -> {:?}, clicked {}",
                        rig.values(),
                        rig.clicked
                    );
                    events = if released { vec![] } else { vec![release(to)] };
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_drag_follows_a_pointer_that_leaves_its_widget() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    for (widget, want) in [(SLIDER, (100.0, 0.0)), (DRAG, (100.0, 20.0))] {
        let from = rig.at(widget);
        let far = from + Vec2::new(200.0, 150.0);
        rig.frame(&[press(from)]);
        rig.frame(&[]);
        rig.frame(&[motion(from, far)]);
        anyhow::ensure!(rig.values() == want, "{widget}: {:?}", rig.values());
        rig.frame(&[release(far)]);
        rig.frame(&[]);
    }
    Ok(())
}

#[test]
fn a_splitter_and_a_scroll_thumb_follow_outside_their_rects() -> anyhow::Result<()> {
    struct Panels;
    impl DockPanels for Panels {
        fn title(&self, panel: &str) -> String {
            panel.to_owned()
        }
        fn show(&mut self, _: &str, _: &mut Ui<'_>) {}
    }
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut tree = DockTree::new(DockNode::split(
        super::Dir::Horizontal,
        vec![
            DockNode::tabs(vec!["a".into()]),
            DockNode::tabs(vec!["c".into()]),
        ],
    ));
    let dock = |gui: &mut Gui, tree: &mut DockTree, events: &[Event]| {
        gui.begin_frame(events, 401, 300, 0.016);
        gui.root().dock(tree, &mut Panels)
    };
    let width = |tree: &mut DockTree, gui: &mut Gui| dock(gui, tree, &[]).tabs[1].1.min.x;
    let before = width(&mut tree, &mut gui);
    let from = Vec2::new(200.0, 150.0);
    let far = Vec2::new(300.0, 500.0);
    drop(dock(&mut gui, &mut tree, &[press(from)]));
    drop(dock(&mut gui, &mut tree, &[motion(from, far)]));
    drop(dock(&mut gui, &mut tree, &[release(far)]));
    let after = width(&mut tree, &mut gui);
    anyhow::ensure!(after > before + 50.0, "splitter: {before} -> {after}");

    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut state = ScrollState::default();
    let scroll = |gui: &mut Gui, state: &mut ScrollState, events: &[Event]| {
        gui.begin_frame(events, 400, 100, 0.016);
        let _ = gui.root().scroll_panel("s", 0.0, 0.0, state, |_, ui| {
            for _ in 0..30 {
                let _ = ui.allocate_row(20.0);
            }
        });
    };
    scroll(&mut gui, &mut state, &[]);
    scroll(&mut gui, &mut state, &[]);
    let thumb = Vec2::new(397.0, 4.0);
    let below = Vec2::new(100.0, 400.0);
    scroll(&mut gui, &mut state, &[press(thumb)]);
    scroll(&mut gui, &mut state, &[motion(thumb, below)]);
    anyhow::ensure!(state.offset() > 300.0, "scroll thumb: {}", state.offset());
    Ok(())
}

#[test]
fn a_dock_tab_drag_cut_off_moves_nothing() -> anyhow::Result<()> {
    struct Panels;
    impl DockPanels for Panels {
        fn title(&self, panel: &str) -> String {
            panel.to_owned()
        }
        fn show(&mut self, _: &str, _: &mut Ui<'_>) {}
    }
    let ctx = WgpuContext::new_blocking(None)?;
    for how in [Cut::Hidden, Cut::WindowLost, Cut::Modal, Cut::Popup] {
        for released in [false, true] {
            let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
            let mut tree = DockTree::new(DockNode::split(
                super::Dir::Horizontal,
                vec![
                    DockNode::tabs(vec!["a".into(), "b".into()]),
                    DockNode::tabs(vec!["c".into()]),
                ],
            ));
            let popup = Id::new("popup");
            let dock = |gui: &mut Gui, tree: &mut DockTree, shown: bool, events: &[Event]| {
                gui.begin_frame(events, 400, 300, 0.016);
                let mut torn = None;
                let mut tabs = Vec::new();
                {
                    let mut ui = gui.root();
                    if shown {
                        let r = ui.dock(tree, &mut Panels);
                        torn = r.torn_out;
                        tabs = r.tabs;
                    }
                    ui.popup(
                        popup,
                        Rect::new(10.0, 250.0, 10.0, 10.0),
                        Vec2::new(40.0, 20.0),
                        |_| {},
                    );
                }
                (torn, tabs)
            };
            let (_, tabs) = dock(&mut gui, &mut tree, true, &[]);
            let tab = tabs
                .iter()
                .find(|(name, _)| name == "b")
                .map(|(_, rect)| rect.center())
                .ok_or_else(|| anyhow::anyhow!("no tab"))?;
            let target = Vec2::new(300.0, 150.0);
            let order = tree.panels();
            drop(dock(&mut gui, &mut tree, true, &[press(tab)]));
            drop(dock(&mut gui, &mut tree, true, &[motion(tab, target)]));
            anyhow::ensure!(
                gui.cursor() == crate::window::event::Cursor::Grabbing,
                "no drag shown"
            );
            let mut shown = true;
            let mut first = Vec::new();
            match how {
                Cut::Hidden => shown = false,
                Cut::WindowLost => first.push(Event::Focused { focused: false }),
                Cut::Modal => gui.open_modal(Id::new("modal"), ModalPolicy::Locked),
                _ => gui.set_open(popup, true),
            }
            let (torn, _) = dock(&mut gui, &mut tree, shown, &first);
            anyhow::ensure!(torn.is_none() && tree.panels() == order, "{how:?}: at once");
            gui.set_modal(None);
            gui.set_open(popup, false);
            let back = if how == Cut::WindowLost {
                vec![Event::Focused { focused: true }]
            } else {
                vec![]
            };
            drop(dock(&mut gui, &mut tree, true, &back));
            if released {
                drop(dock(&mut gui, &mut tree, true, &[release(target)]));
            }
            let (torn, _) = dock(&mut gui, &mut tree, true, &[]);
            drop(dock(&mut gui, &mut tree, true, &[release(target)]));
            anyhow::ensure!(
                torn.is_none() && tree.panels() == order,
                "{how:?} released {released}: {:?} torn {torn:?}",
                tree.panels()
            );
        }
    }
    Ok(())
}

/// A press that was cut still started on the GUI: what is under it must not take over.
#[test]
fn a_cut_press_still_belongs_to_the_gui() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let from = rig.at(SLIDER);
    let away = Vec2::new(390.0, 290.0);
    rig.frame(&[press(from)]);
    rig.cut(Cut::Hidden, &[motion(from, away)]);
    rig.restore(Cut::Hidden);
    for _ in 0..3 {
        rig.frame(&[]);
        anyhow::ensure!(rig.gui.wants_pointer(), "while held");
    }
    rig.frame(&[release(away)]);
    anyhow::ensure!(rig.gui.wants_pointer(), "as it comes up");
    rig.frame(&[]);
    anyhow::ensure!(!rig.gui.wants_pointer(), "after it came up");
    rig.frame(&[press(from)]);
    rig.cut(Cut::Hidden, &[]);
    rig.restore(Cut::Hidden);
    rig.frame(&[release(from), press(away)]);
    anyhow::ensure!(!rig.gui.wants_pointer(), "a press on nothing");
    rig.frame(&[release(away)]);
    // Cut, released and pressed again within one frame: the new press is its own.
    rig.frame(&[press(from)]);
    rig.cut(Cut::Hidden, &[]);
    rig.restore(Cut::Hidden);
    rig.frame(&[release(from)]);
    rig.frame(&[press(from)]);
    rig.frame(&[motion(from, away)]);
    anyhow::ensure!(rig.slider == 100.0, "{}", rig.slider);
    Ok(())
}

/// Scrolling moves the widget under a held pointer; a long frame and a pointer outside
/// the window change nothing either.
#[test]
fn a_drag_survives_scrolling_slow_frames_and_leaving_the_window() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut state = ScrollState::default();
    let mut value = 0.0;
    let mut at = Rect::new(0.0, 0.0, 0.0, 0.0);
    let mut frame = |events: &[Event], dt: f32, value: &mut f32, scrolled: Option<f32>| {
        if let Some(offset) = scrolled {
            state.set_offset(offset);
        }
        gui.begin_frame(events, 400, 100, dt);
        let _ = gui.root().scroll_panel("s", 0.0, 0.0, &mut state, |_, ui| {
            let _ = ui.allocate_row(40.0);
            ui.set_next_width(100.0);
            at = ui.slider(value, Range::new(0.0, 100.0)).rect;
            for _ in 0..30 {
                let _ = ui.allocate_row(20.0);
            }
        });
        at
    };
    let _ = frame(&[], 0.016, &mut value, None);
    let from = frame(&[], 0.016, &mut value, None).center();
    let _ = frame(&[press(from)], 0.016, &mut value, None);
    // The application scrolls; the wheel itself is the slider's while it is held.
    let _ = frame(&[], 0.016, &mut value, Some(200.0));
    let moved = frame(&[], 5.0, &mut value, None);
    anyhow::ensure!(moved.max.y < 0.0, "not scrolled away: {moved:?}");
    let _ = frame(
        &[motion(from, Vec2::new(900.0, -700.0))],
        0.016,
        &mut value,
        None,
    );
    anyhow::ensure!(value == 100.0, "{value}");
    let _ = frame(
        &[motion(from, Vec2::new(-900.0, 700.0))],
        5.0,
        &mut value,
        None,
    );
    anyhow::ensure!(value == 0.0, "{value}");
    Ok(())
}

#[test]
fn a_tree_drag_cut_off_drops_nothing() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for (how, sense) in ["control", "not built", "window", "modal", "popup"]
        .into_iter()
        .flat_map(|how| [(how, Sense::DRAG), (how, Sense::CLICK)])
    {
        let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
        let mut drag = TreeDrag::default();
        let popup = Id::new("popup");
        let mut frame = |gui: &mut Gui, built: bool, events: &[Event]| {
            gui.begin_frame(events, 400, 300, 0.016);
            if built {
                drag.begin_frame(gui, true);
                let mut ui = gui.root();
                for row in 0..2_u32 {
                    let y = f32::from(u8::from(row == 1)) * 40.0;
                    let r =
                        ui.interact(Id::new(("row", row)), Rect::new(0.0, y, 100.0, 20.0), sense);
                    let _ = drag.row(&mut ui, row, &r, true);
                }
                drag.finish(&mut ui, |_, _, at| Some(at)).is_some()
            } else {
                false
            }
        };
        let (from, to) = (Vec2::new(10.0, 10.0), Vec2::new(10.0, 50.0));
        let _ = frame(&mut gui, true, &[]);
        let _ = frame(&mut gui, true, &[press(from)]);
        let _ = frame(&mut gui, true, &[motion(from, to)]);
        let mut built = true;
        let mut first = Vec::new();
        match how {
            "not built" => built = false,
            "window" => first.push(Event::Focused { focused: false }),
            "modal" => gui.open_modal(Id::new("modal"), ModalPolicy::Locked),
            "popup" => gui.set_open(popup, true),
            _ => {}
        }
        let _ = frame(&mut gui, built, &first);
        gui.set_modal(None);
        gui.set_open(popup, false);
        let back = match how {
            "window" => vec![Event::Focused { focused: true }],
            _ => Vec::new(),
        };
        let _ = frame(&mut gui, true, &back);
        let dropped = frame(&mut gui, true, &[release(to)]);
        anyhow::ensure!(dropped == (how == "control"), "{how}: {dropped}");
    }
    Ok(())
}

#[test]
fn a_splitter_and_a_scroll_thumb_do_not_resume() -> anyhow::Result<()> {
    struct Panels;
    impl DockPanels for Panels {
        fn title(&self, panel: &str) -> String {
            panel.to_owned()
        }
        fn show(&mut self, _: &str, _: &mut Ui<'_>) {}
    }
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut tree = DockTree::new(DockNode::split(
        super::Dir::Horizontal,
        vec![
            DockNode::tabs(vec!["a".into()]),
            DockNode::tabs(vec!["c".into()]),
        ],
    ));
    let dock = |gui: &mut Gui, tree: &mut DockTree, events: &[Event]| {
        gui.begin_frame(events, 401, 300, 0.016);
        gui.root().dock(tree, &mut Panels).tabs[1].1.min.x
    };
    let before = dock(&mut gui, &mut tree, &[]);
    let from = Vec2::new(200.0, 150.0);
    let far = Vec2::new(300.0, 150.0);
    let _ = dock(&mut gui, &mut tree, &[press(from)]);
    gui.begin_frame(&[], 401, 300, 0.016);
    let _ = dock(&mut gui, &mut tree, &[motion(from, far)]);
    let after = dock(&mut gui, &mut tree, &[]);
    anyhow::ensure!(after == before, "splitter: {before} -> {after}");

    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut state = ScrollState::default();
    let scroll = |gui: &mut Gui, state: &mut ScrollState, events: &[Event]| {
        gui.begin_frame(events, 400, 100, 0.016);
        let _ = gui.root().scroll_panel("s", 0.0, 0.0, state, |_, ui| {
            for _ in 0..30 {
                let _ = ui.allocate_row(20.0);
            }
        });
    };
    scroll(&mut gui, &mut state, &[]);
    scroll(&mut gui, &mut state, &[]);
    let thumb = Vec2::new(397.0, 4.0);
    scroll(&mut gui, &mut state, &[press(thumb)]);
    gui.begin_frame(&[], 400, 100, 0.016);
    scroll(
        &mut gui,
        &mut state,
        &[motion(thumb, Vec2::new(397.0, 90.0))],
    );
    scroll(&mut gui, &mut state, &[]);
    anyhow::ensure!(state.offset() == 0.0, "thumb: {}", state.offset());
    Ok(())
}

#[test]
fn a_text_selection_follows_the_pointer_until_it_is_cut() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for cut in [false, true] {
        let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
        let mut text = String::from("abcdefgh");
        let id = Id::new("text");
        let mut rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        let mut frame = |gui: &mut Gui, shown: bool, events: &[Event], text: &mut String| {
            gui.begin_frame(events, 400, 300, 0.016);
            if shown {
                let mut ui = gui.root();
                rect = ui
                    .text_input_sized(id, text, Vec2::new(200.0, 22.0))
                    .response
                    .rect;
            }
            rect
        };
        let rect = frame(&mut gui, true, &[], &mut text);
        let from = Vec2::new(rect.min.x + 6.0, rect.center().y);
        let to = Vec2::new(390.0, 290.0);
        let _ = frame(&mut gui, true, &[press(from)], &mut text);
        if cut {
            let _ = frame(&mut gui, false, &[], &mut text);
        }
        let _ = frame(&mut gui, true, &[motion(from, to)], &mut text);
        let typed = Event::Text { text: "X".into() };
        let _ = frame(&mut gui, true, &[release(to), typed], &mut text);
        // Without the cut the drag selected everything, which the letter replaced.
        anyhow::ensure!((text == "X") != cut, "cut {cut}: {text:?}");
    }
    Ok(())
}

/// A lost click on a button that stops a robot is worse than a resumed one.
#[test]
fn a_click_survives_a_frame_without_its_button() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for how in ["disabled", "hidden", "popup flag"] {
        for lasting in [1, 2, 30] {
            let mut rig = Rig::new(&ctx);
            let at = rig.at(BUTTON);
            rig.frame(&[press(at)]);
            match how {
                "disabled" => rig.enabled = [false; WIDGETS],
                "hidden" => rig.hidden = [true; WIDGETS],
                _ => {}
            }
            for _ in 0..lasting {
                if how == "popup flag" {
                    rig.gui.set_open(Id::new("never drawn"), true);
                }
                rig.frame(&[]);
            }
            rig.enabled = [true; WIDGETS];
            rig.hidden = [false; WIDGETS];
            rig.frame(&[release(at)]);
            anyhow::ensure!(rig.clicked, "{how} for {lasting}");
        }
    }
    Ok(())
}

/// The release found no widget: the next press is nevertheless its own.
#[test]
fn a_release_nothing_took_does_not_swallow_the_next_press() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let (button, slider) = (rig.at(BUTTON), rig.at(SLIDER));
    rig.frame(&[press(button)]);
    rig.hidden = [true; WIDGETS];
    rig.frame(&[release(button)]);
    rig.hidden = [false; WIDGETS];
    rig.frame(&[press(slider)]);
    anyhow::ensure!(rig.slider == 50.0, "{}", rig.slider);
    Ok(())
}

#[test]
fn a_capture_taken_by_hand_before_a_press_keeps_the_press_to_itself() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let button = rig.at(BUTTON);
    rig.gui.set_active(Id::new("other"));
    rig.frame(&[press(button)]);
    rig.frame(&[release(button)]);
    anyhow::ensure!(!rig.clicked);
    Ok(())
}

/// Only a popup that is really drawn interrupts. A number field cannot tell in the frame
/// one is opened, and waits that frame out.
#[test]
fn an_open_flag_no_popup_answers_to_interrupts_no_drag() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    for widget in [SLIDER, DRAG, REGION] {
        let mut rig = Rig::new(&ctx);
        let from = rig.at(widget);
        rig.frame(&[press(from)]);
        let mut at = from;
        for step in 1..5_u8 {
            // A new one each frame.
            rig.gui.set_open(Id::new(("never drawn", step)), true);
            let to = from + Vec2::new(f32::from(step) * 8.0, 0.0);
            let before = rig.values();
            rig.frame(&[motion(at, to)]);
            at = to;
            anyhow::ensure!(
                if widget == DRAG {
                    rig.values() == before
                } else {
                    rig.values() != before || widget == REGION && rig.steered
                },
                "widget {widget} step {step}: {before:?}"
            );
        }
        rig.frame(&[]);
        anyhow::ensure!(
            widget != DRAG || (rig.drag - 3.2).abs() < 1e-4,
            "{}",
            rig.drag
        );
    }
    Ok(())
}

/// A widget pressed in a frame that covers it after all never has that press.
#[test]
fn a_press_taken_under_a_cover_does_not_wake_up() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let (id, popup) = (Id::new("w"), Id::new("popup"));
    let area = Rect::new(0.0, 0.0, 20.0, 20.0);
    gui.begin_frame(&[press(Vec2::new(5.0, 5.0))], 400, 300, 0.016);
    // Something built before the widget opens a popup in the frame of the press.
    gui.set_open(popup, true);
    let _ = gui.interact(id, area, Sense::DRAG);
    gui.register_popup(Rect::new(200.0, 200.0, 20.0, 20.0));
    gui.set_open(popup, false);
    for _ in 0..3 {
        gui.begin_frame(&[], 400, 300, 0.016);
        let r = gui.interact(id, area, Sense::DRAG);
        anyhow::ensure!(!r.dragged, "woke up");
    }
    Ok(())
}

#[test]
fn a_hand_capture_is_the_widgets_once_it_interacts_and_only_for_that_press() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let id = Id::new("w");
    let area = Rect::new(0.0, 0.0, 20.0, 20.0);
    let at = Vec2::new(5.0, 5.0);
    // Taken by hand, then kept by interacting: gone once it stops.
    gui.begin_frame(&[press(Vec2::new(100.0, 100.0))], 400, 300, 0.016);
    gui.set_active(id);
    gui.begin_frame(&[], 400, 300, 0.016);
    anyhow::ensure!(gui.interact(id, area, Sense::DRAG).dragged);
    gui.begin_frame(&[], 400, 300, 0.016);
    gui.begin_frame(&[], 400, 300, 0.016);
    anyhow::ensure!(!gui.is_active(id), "kept after it stopped interacting");
    // The next press: a widget's capture in an earlier one does not bind this one.
    gui.begin_frame(&[release(at)], 400, 300, 0.016);
    gui.begin_frame(&[press(at)], 400, 300, 0.016);
    let _ = gui.interact(id, area, Sense::DRAG);
    gui.begin_frame(&[release(at)], 400, 300, 0.016);
    let _ = gui.interact(id, area, Sense::DRAG);
    gui.begin_frame(&[], 400, 300, 0.016);
    gui.begin_frame(&[press(Vec2::new(100.0, 100.0))], 400, 300, 0.016);
    gui.set_active(id);
    gui.begin_frame(&[], 400, 300, 0.016);
    gui.begin_frame(&[], 400, 300, 0.016);
    anyhow::ensure!(gui.is_active(id), "a hand capture was taken for a widget's");
    Ok(())
}

/// A surface an application registers covers what is below without any popup flag.
#[test]
fn a_registered_surface_cuts_a_capture() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let id = Id::new("w");
    let area = Rect::new(0.0, 0.0, 20.0, 20.0);
    gui.begin_frame(&[press(Vec2::new(5.0, 5.0))], 400, 300, 0.016);
    let _ = gui.interact(id, area, Sense::DRAG);
    gui.register_popup(Rect::new(200.0, 200.0, 20.0, 20.0));
    gui.begin_frame(&[], 400, 300, 0.016);
    let r = gui.interact(id, area, Sense::DRAG);
    anyhow::ensure!(!r.dragged, "dragged under it");
    gui.begin_frame(&[], 400, 300, 0.016);
    let r = gui.interact(id, area, Sense::DRAG);
    anyhow::ensure!(!r.dragged, "woke up");
    Ok(())
}

/// A capture an application takes itself has no widget to be built.
#[test]
fn a_capture_taken_by_hand_lasts_until_the_button_is_up() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let id = Id::new("by hand");
    gui.begin_frame(&[press(Vec2::new(5.0, 5.0))], 400, 300, 0.016);
    gui.set_active(id);
    for _ in 0..3 {
        gui.begin_frame(&[], 400, 300, 0.016);
        anyhow::ensure!(gui.is_active(id), "dropped while held");
    }
    gui.begin_frame(&[Event::Focused { focused: false }], 400, 300, 0.016);
    anyhow::ensure!(!gui.is_active(id), "kept without the window");
    // Given back to a widget that just released it, it is that widget's capture again.
    let area = Rect::new(0.0, 0.0, 20.0, 20.0);
    let at = Vec2::new(5.0, 5.0);
    gui.begin_frame(&[Event::Focused { focused: true }], 400, 300, 0.016);
    gui.begin_frame(&[press(at), release(at), press(at)], 400, 300, 0.016);
    let r = gui.interact(id, area, Sense::DRAG);
    anyhow::ensure!(r.pressed && r.drag_released);
    gui.set_active(id);
    gui.begin_frame(&[], 400, 300, 0.016);
    anyhow::ensure!(gui.is_active(id), "dropped while its widget was built");
    gui.begin_frame(&[], 400, 300, 0.016);
    anyhow::ensure!(!gui.is_active(id), "kept without its widget");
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

    fn widget(&mut self) -> usize {
        usize::try_from(self.below(4)).unwrap_or(0)
    }
}

/// Random presses, moves and releases among random cuts. A widget acts only for a
/// press it has held uncut; and after any history a new press in the frame that ends
/// the cuts works, wherever the pointer then goes.
#[test]
fn random_cuts_leave_only_fresh_presses() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let (mut acted, mut returned, mut followed) = (0_usize, 0_usize, 0_usize);
    for run in 0..300 {
        let mut rig = Rig::new(&ctx);
        let centers = [rig.at(0), rig.at(1), rig.at(2), rig.at(3)];
        let mut focused = true;
        let mut down = false;
        let mut mouse = Vec2::ZERO;
        // Whether the current press is this widget's and nothing has cut it.
        let mut held = [false; WIDGETS];
        let mut popup_before = false;
        let mut modal_before = false;
        let mut modal = false;
        let mut script = Vec::new();
        // Whether the button holds a press: only the window takes it away.
        let mut pressed_button = false;
        for frame in 0..80 {
            for i in 0..WIDGETS {
                if random.one_in(if rig.enabled[i] { 15 } else { 2 }) {
                    rig.enabled[i] = !rig.enabled[i];
                }
                if random.one_in(if rig.hidden[i] { 2 } else { 25 }) {
                    rig.hidden[i] = !rig.hidden[i];
                }
            }
            if random.one_in(if modal { 2 } else { 30 }) {
                modal = !modal;
                rig.set_modal(modal);
            }
            if random.one_in(if rig.popup { 2 } else { 30 }) {
                rig.popup = !rig.popup;
            }
            if random.one_in(12) {
                rig.gui.set_open(Id::new(("never drawn", run, frame)), true);
            }
            let mut events = Vec::new();
            let mut lost = false;
            if random.one_in(if focused { 25 } else { 3 }) {
                focused = !focused;
                lost = !focused;
                down &= focused;
                events.push(Event::Focused { focused });
            }
            let mut pressed_on = None;
            let mut released = false;
            if focused {
                if !down && random.one_in(3) {
                    let widget = random.widget();
                    events.push(press(centers[widget]));
                    mouse = centers[widget];
                    down = true;
                    pressed_on = Some(widget);
                }
                if random.one_in(2) {
                    let to = centers[random.widget()]
                        + Vec2::new(
                            if random.one_in(2) { 37.0 } else { -23.0 },
                            if random.one_in(4) { 90.0 } else { 0.0 },
                        );
                    events.push(motion(mouse, to));
                    mouse = to;
                }
                if down && random.one_in(4) {
                    events.push(release(mouse));
                    down = false;
                    released = true;
                }
            }
            script.push(format!(
                "{frame}: enabled {:?} hidden {:?} modal {modal} popup {} focused {focused} \
                 press {pressed_on:?} release {released} at {mouse}",
                rig.enabled, rig.hidden, rig.popup
            ));
            // A slow frame is no interruption.
            rig.dt = if random.one_in(8) { 2.0 } else { 0.016 };
            let before = rig.values();
            rig.frame(&events);
            let after = rig.values();
            let changed = [
                before.0 != after.0,
                before.1 != after.1,
                rig.clicked,
                rig.steered,
            ];
            let covered = modal || modal_before || popup_before;
            let there = rig.enabled[BUTTON] && !rig.hidden[BUTTON] && !covered;
            if pressed_on.is_some() {
                pressed_button = pressed_on == Some(BUTTON) && there;
            }
            // Opening a modal takes every capture, as on the base.
            pressed_button &= focused && !lost && !modal;
            let want = released && pressed_button && there && rig.rects[BUTTON].contains(mouse);
            anyhow::ensure!(
                rig.clicked == want,
                "run {run}: the button: {} want {want}\n{}",
                rig.clicked,
                script[script.len().saturating_sub(8)..].join("\n")
            );
            pressed_button &= !released;
            for i in [SLIDER, DRAG, REGION] {
                let cut = !rig.enabled[i]
                    || rig.hidden[i]
                    || !focused
                    || lost
                    || modal
                    || modal_before
                    || popup_before;
                if pressed_on.is_some() {
                    held[i] = pressed_on == Some(i);
                }
                held[i] &= !cut;
                // A slider under a new range or a clamp never moves by itself here.
                anyhow::ensure!(
                    !changed[i] || held[i],
                    "run {run}: widget {i} acted on no fresh press:\n{}",
                    script[script.len().saturating_sub(8)..].join("\n")
                );
                acted += usize::from(changed[i]);
                held[i] &= !released;
            }
            // A drag nothing has cut follows the pointer, wherever that is.
            if held[SLIDER] && down {
                let track = rig.rects[SLIDER];
                let want = ((mouse.x - track.min.x - 5.0) / (track.width() - 10.0)).clamp(0.0, 1.0)
                    * 100.0;
                anyhow::ensure!(
                    (rig.slider - want).abs() < 0.01,
                    "run {run}: the drag was interrupted: {} want {want}\n{}",
                    rig.slider,
                    script[script.len().saturating_sub(8)..].join("\n")
                );
                followed += 1;
            }
            popup_before = rig.popup && rig.gui.is_open(Id::new("popup"));
            modal_before = modal;

            if random.one_in(20) {
                // Let go, uncover, and let the last click run out.
                if down {
                    rig.frame(&[release(mouse)]);
                    down = false;
                }
                modal = false;
                rig.set_modal(false);
                rig.popup = false;
                // Every field is there for the Escape that closes what was opened.
                rig.enabled = [true; WIDGETS];
                rig.hidden = [false; WIDGETS];
                // A double click may have left the number open for typing.
                rig.frame(&[Event::KeyPress {
                    key: crate::window::event::Key::Escape,
                    modifiers: Modifiers::default(),
                    handled: false,
                }]);
                for _ in 0..30 {
                    rig.frame(&[]);
                }
                let widget = random.widget();
                let from = centers[widget];
                let far = from + Vec2::new(250.0, 120.0);
                let mut events = Vec::new();
                if !focused {
                    events.push(Event::Focused { focused: true });
                    focused = true;
                }
                events.push(press(from));
                (rig.slider, rig.drag) = (0.0, 0.0);
                rig.frame(&events);
                let claimed = rig.steered;
                if widget == BUTTON {
                    rig.frame(&[release(from)]);
                } else {
                    rig.frame(&[motion(from, far)]);
                    rig.frame(&[release(far)]);
                }
                let works = match widget {
                    SLIDER => rig.slider == 100.0,
                    // A double click would open the number instead of dragging it.
                    DRAG => rig.drag == 25.0,
                    REGION => true,
                    _ => rig.clicked,
                };
                anyhow::ensure!(
                    works && (widget != REGION || claimed),
                    "run {run}: a fresh press on {widget} was lost: {:?}\n{}",
                    rig.values(),
                    script[script.len().saturating_sub(8)..].join("\n")
                );
                returned += 1;
                held = [false; WIDGETS];
                pressed_button = false;
                popup_before = false;
                modal_before = false;
                mouse = far;
            }
        }
    }
    anyhow::ensure!(
        acted > 500 && returned > 500 && followed > 100,
        "too few: {acted} {returned} {followed}"
    );
    Ok(())
}

/// A row's click is a click: a frame without the tree ends its drag, not its capture.
#[test]
fn a_tree_row_click_survives_a_frame_without_the_tree() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut drag = TreeDrag::default();
    let mut frame = |gui: &mut Gui, built: bool, events: &[Event]| {
        gui.begin_frame(events, 400, 300, 0.016);
        if !built {
            return false;
        }
        drag.begin_frame(gui, true);
        let mut ui = gui.root();
        let area = Rect::new(0.0, 0.0, 100.0, 20.0);
        let r = ui.interact(Id::new("row"), area, Sense::CLICK);
        let _ = drag.row(&mut ui, 0_u32, &r, true);
        let _ = drag.finish(&mut ui, |_, _, at| Some(at));
        r.clicked
    };
    let at = Vec2::new(10.0, 10.0);
    let _ = frame(&mut gui, true, &[]);
    let _ = frame(&mut gui, true, &[press(at)]);
    let _ = frame(&mut gui, false, &[]);
    anyhow::ensure!(frame(&mut gui, true, &[release(at)]));
    Ok(())
}

/// Beginning a tree twice in one frame is not a frame without it.
#[test]
fn a_tree_begun_twice_in_a_frame_keeps_its_drag() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
    let mut drag = TreeDrag::default();
    let mut frame = |events: &[Event]| {
        gui.begin_frame(events, 400, 300, 0.016);
        drag.begin_frame(&mut gui, true);
        drag.begin_frame(&mut gui, true);
        let mut ui = gui.root();
        let mut dropped = false;
        for row in 0..2_u32 {
            let top = 20.0 * row as f32;
            let area = Rect::new(0.0, top, 100.0, top + 20.0);
            let r = ui.interact(Id::new(("row", row)), area, Sense::DRAG);
            let _ = drag.row(&mut ui, row, &r, true);
        }
        dropped |= drag.finish(&mut ui, |_, _, at| Some(at)).is_some();
        dropped
    };
    let (from, to) = (Vec2::new(10.0, 10.0), Vec2::new(10.0, 30.0));
    let _ = frame(&[]);
    let _ = frame(&[press(from)]);
    let _ = frame(&[Event::MouseMotion {
        delta: (to - from).into(),
        position: to.into(),
        modifiers: Modifiers::default(),
        handled: false,
    }]);
    anyhow::ensure!(frame(&[release(to)]));
    Ok(())
}

/// A capture by hand is spared the one frame it is taken before, no longer.
#[test]
fn a_release_nothing_took_is_cleared_after_a_capture_by_hand() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let (button, slider) = (rig.at(BUTTON), rig.at(SLIDER));
    rig.gui.set_active(Id::new("other"));
    rig.frame(&[]);
    rig.frame(&[press(button)]);
    rig.hidden = [true; WIDGETS];
    rig.frame(&[release(button)]);
    rig.hidden = [false; WIDGETS];
    rig.frame(&[press(slider)]);
    anyhow::ensure!(rig.slider == 50.0, "{}", rig.slider);
    Ok(())
}

/// A drag's capture that has ended leaves nothing on the next one taken by hand under
/// the same id, whenever it is taken.
#[test]
fn a_capture_taken_by_hand_after_a_drag_is_not_that_drags() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let away = Vec2::new(390.0, 290.0);
    let mut failed = Vec::new();
    for widget in [SLIDER, DRAG, REGION] {
        for case in [
            "between the release and the press",
            "as the press comes with the release",
            "a frame after the two",
            "after clear_active",
            "after a release nothing took",
            "in the frame of the next press",
        ] {
            let mut rig = Rig::new(&ctx);
            let (from, id) = (rig.at(widget), rig.ids[widget]);
            rig.frame(&[press(from)]);
            match case {
                "between the release and the press" => {
                    rig.frame(&[release(from)]);
                    rig.gui.set_active(id);
                    rig.hidden = [true; WIDGETS];
                    rig.frame(&[press(away)]);
                }
                "as the press comes with the release" => {
                    rig.frame(&[release(from), press(away)]);
                    rig.gui.set_active(id);
                    rig.hidden = [true; WIDGETS];
                }
                "a frame after the two" => {
                    rig.frame(&[release(from), press(away)]);
                    rig.hidden = [true; WIDGETS];
                    rig.frame(&[]);
                    rig.gui.set_active(id);
                }
                "after clear_active" => {
                    rig.frame(&[]);
                    rig.gui.clear_active();
                    rig.gui.set_active(id);
                    rig.hidden = [true; WIDGETS];
                }
                "after a release nothing took" => {
                    rig.hidden = [true; WIDGETS];
                    rig.frame(&[release(from)]);
                    rig.gui.set_active(id);
                    rig.frame(&[press(away)]);
                }
                _ => {
                    rig.frame(&[release(from)]);
                    rig.hidden = [true; WIDGETS];
                    rig.frame(&[press(away)]);
                    rig.gui.set_active(id);
                }
            }
            for held in 0..5 {
                rig.frame(&[]);
                if !rig.gui.is_active(id) {
                    failed.push(format!("widget {widget}, {case}: gone after {held} frames"));
                    break;
                }
            }
        }
    }
    anyhow::ensure!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

/// Taking again what a drag holds does not make it a capture by hand.
#[test]
fn taking_what_a_drag_holds_again_leaves_it_the_drags() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let (from, id) = (rig.at(SLIDER), rig.ids[SLIDER]);
    rig.frame(&[press(from)]);
    rig.frame(&[]);
    rig.gui.set_active(id);
    rig.hidden = [true; WIDGETS];
    rig.frame(&[]);
    rig.frame(&[]);
    anyhow::ensure!(!rig.gui.is_active(id));
    Ok(())
}

/// The popup is open but not drawn yet, so nothing covers the field as far as `interact`
/// knows: the field must not act on this frame's input all the same.
#[test]
fn a_popup_opened_before_a_held_number_field_takes_that_frames_input() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut failed = Vec::new();
    for commit in [NumberCommit::default(), ENTER_ONLY] {
        for late in [false, true] {
            for released in [false, true] {
                let mut rig = Rig::new(&ctx);
                rig.commit = commit;
                let from = rig.at(DRAG);
                let (near, far) = (from + Vec2::new(10.0, 0.0), from + Vec2::new(30.0, 0.0));
                rig.frame(&[press(from)]);
                rig.frame(&[motion(from, near)]);
                let held = rig.drag;
                if late {
                    rig.late_popup = true;
                } else {
                    rig.popup = true;
                }
                rig.frame(&[if released {
                    release(far)
                } else {
                    motion(near, far)
                }]);
                let live = rig.number_live;
                // Drawn from that frame on, then closed: the drag is over.
                rig.late_popup = false;
                rig.popup = true;
                rig.frame(&[]);
                rig.popup = false;
                rig.frame(&[]);
                rig.frame(&[motion(near, far)]);
                let draft = rig.gui.string(rig.ids[DRAG].with("edit")).cloned();
                if rig.drag != held || live || draft.is_some() {
                    failed.push(format!(
                        "{commit:?} late {late} released {released}: {held} -> {}, \
                         reported {live}, draft {draft:?}",
                        rig.drag
                    ));
                }
            }
        }
    }
    anyhow::ensure!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

/// A popup that is never drawn costs a held number field one frame, not the drag.
#[test]
fn a_number_drag_waits_one_frame_for_a_popup_and_goes_on_without_it() -> anyhow::Result<()> {
    let ctx = WgpuContext::new_blocking(None)?;
    let mut rig = Rig::new(&ctx);
    let from = rig.at(DRAG);
    let to = from + Vec2::new(30.0, 0.0);
    rig.frame(&[press(from)]);
    rig.gui.set_open(Id::new("never drawn"), true);
    rig.frame(&[motion(from, to)]);
    anyhow::ensure!(rig.drag == 0.0, "in the frame it is opened: {}", rig.drag);
    rig.frame(&[]);
    anyhow::ensure!(rig.drag == 3.0 && rig.number_live, "after it: {}", rig.drag);
    Ok(())
}
