//! Composing into text fields through injected IME events.

use glam::Vec2;

use super::{Gui, Id, Range, Rect, ScrollState, TextResponse, TextStyle, Ui};
use crate::{
    scene::OffscreenTarget,
    window::event::{Event, ImeEvent, Key, Modifiers, MouseButton},
    window::{ImeRequest, WindowIme},
    ClearState, WgpuContext,
};

const SIZE: Vec2 = Vec2::new(180.0, 26.0);
/// The horizontal extent of the text inside a field of `SIZE` at the window's edge.
const LEFT: f32 = 5.0;
const RIGHT: f32 = SIZE.x - LEFT;

fn width(gui: &mut Gui, text: &str) -> f32 {
    let size = gui.style().font_size;
    gui.measure_styled(text, size, TextStyle::MONO).x
}

fn gui() -> anyhow::Result<Gui> {
    let ctx = WgpuContext::new_blocking(None)?;
    Ok(Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm))
}

fn key(key: Key) -> Event {
    Event::KeyPress {
        key,
        modifiers: Modifiers::default(),
        handled: false,
    }
}

fn preedit(text: &str) -> Event {
    Event::Ime(ImeEvent::Preedit {
        text: text.into(),
        cursor: Some((text.len(), text.len())),
    })
}

fn commit(text: &str) -> Event {
    Event::Ime(ImeEvent::Commit(text.into()))
}

fn id() -> Id {
    Id::new("ime-field")
}

fn frame(gui: &mut Gui, text: &mut String, events: &[Event]) -> TextResponse {
    gui.begin_frame(events, 400, 200, 0.016);
    gui.root().text_input_sized(id(), text, SIZE)
}

/// A focused field that has asked for the IME.
fn focused(text: &str) -> anyhow::Result<(Gui, String, ImeRequest)> {
    let mut gui = gui()?;
    let mut text = String::from(text);
    gui.set_focus(Some(id()));
    let _ = frame(&mut gui, &mut text, &[]);
    let request = gui
        .ime_request()
        .ok_or_else(|| anyhow::anyhow!("a focused field did not ask for the IME"))?;
    Ok((gui, text, request))
}

#[test]
fn the_ime_is_requested_only_by_a_focused_enabled_field() -> anyhow::Result<()> {
    let mut idle = gui()?;
    let mut text = String::new();
    let _ = frame(&mut idle, &mut text, &[]);
    anyhow::ensure!(idle.ime_request().is_none());

    let (mut gui, mut text, _) = focused("")?;
    gui.begin_frame(&[], 400, 200, 0.016);
    let mut ui = gui.root();
    ui.set_enabled(false);
    let _ = ui.text_input_sized(id(), &mut text, SIZE);
    anyhow::ensure!(gui.ime_request().is_none(), "disabled");
    let _ = frame(&mut gui, &mut text, &[]);
    anyhow::ensure!(gui.ime_request().is_some());
    gui.begin_frame(&[], 400, 200, 0.016);
    anyhow::ensure!(gui.ime_request().is_none(), "not drawn");
    let _ = frame(&mut gui, &mut text, &[Event::Focused { focused: false }]);
    anyhow::ensure!(gui.ime_request().is_none(), "window in the background");
    let _ = frame(&mut gui, &mut text, &[Event::Focused { focused: true }]);
    anyhow::ensure!(gui.ime_request().is_some());
    let _ = frame(&mut gui, &mut text, &[key(Key::Escape)]);
    let _ = frame(&mut gui, &mut text, &[]);
    anyhow::ensure!(gui.ime_request().is_none(), "focus gone");
    Ok(())
}

#[test]
fn preedit_stays_out_of_the_value_until_commit_replaces_the_selection() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("古い")?;
    let select_all = Event::KeyPress {
        key: Key::A,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        handled: false,
    };
    let _ = frame(&mut gui, &mut text, &[select_all]);
    let response = frame(&mut gui, &mut text, &[preedit("にほん")]);
    anyhow::ensure!(text == "古い");
    anyhow::ensure!(!response.changed);
    let response = frame(&mut gui, &mut text, &[preedit(""), commit("日本")]);
    anyhow::ensure!(text == "日本");
    anyhow::ensure!(response.changed);
    // Commit goes in at the caret.
    let _ = frame(&mut gui, &mut text, &[key(Key::Left)]);
    let _ = frame(&mut gui, &mut text, &[preedit("の"), commit("の")]);
    anyhow::ensure!(text == "日の本");
    let _ = frame(&mut gui, &mut text, &[key(Key::Backspace)]);
    anyhow::ensure!(text == "日本");
    Ok(())
}

#[test]
fn keys_do_nothing_to_the_field_while_composing() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("値")?;
    let _ = frame(&mut gui, &mut text, &[preedit("に")]);
    for pressed in [
        Key::Enter,
        Key::Escape,
        Key::Backspace,
        Key::Delete,
        Key::Left,
        Key::Tab,
    ] {
        let response = frame(&mut gui, &mut text, &[key(pressed)]);
        anyhow::ensure!(!response.submitted, "{pressed:?}");
        anyhow::ensure!(gui.has_focus(id()), "{pressed:?}");
        anyhow::ensure!(!gui.key_pressed(pressed), "{pressed:?}");
        anyhow::ensure!(text == "値", "{pressed:?}");
    }
    let _ = frame(&mut gui, &mut text, &[commit("日")]);
    anyhow::ensure!(text == "値日", "the caret did not move");
    Ok(())
}

#[test]
fn the_enter_that_confirms_a_composition_does_not_submit() -> anyhow::Result<()> {
    for batch in [
        vec![preedit(""), commit("日本"), key(Key::Enter)],
        vec![key(Key::Enter), preedit(""), commit("日本")],
    ] {
        let (mut gui, mut text, _) = focused("")?;
        let _ = frame(&mut gui, &mut text, &[preedit("にほん")]);
        let response = frame(&mut gui, &mut text, &batch);
        anyhow::ensure!(text == "日本");
        anyhow::ensure!(!response.submitted);
        anyhow::ensure!(gui.has_focus(id()));
        anyhow::ensure!(frame(&mut gui, &mut text, &[key(Key::Enter)]).submitted);
    }
    Ok(())
}

#[test]
fn a_commit_and_the_same_key_text_insert_once() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("")?;
    let echo = Event::Text { text: "あ".into() };
    let _ = frame(&mut gui, &mut text, &[commit("あ"), echo.clone()]);
    let _ = frame(&mut gui, &mut text, &[echo, commit("あ")]);
    anyhow::ensure!(text == "ああ");
    // Several commits in one frame all arrive.
    let _ = frame(
        &mut gui,
        &mut text,
        &[commit("こ"), commit("ん"), commit("に")],
    );
    anyhow::ensure!(text == "ああこんに");
    Ok(())
}

#[test]
fn an_abandoned_composition_never_reaches_a_value() -> anyhow::Result<()> {
    // Focus moves to another field while composing; the late commit belongs to neither.
    let (mut gui, mut first, request) = focused("")?;
    let other = Id::new("other");
    let mut second = String::new();
    let both = |gui: &mut Gui, first: &mut String, second: &mut String, events: &[Event]| {
        gui.begin_frame(events, 400, 200, 0.016);
        let mut ui = gui.root();
        let _ = ui.text_input_sized(id(), first, SIZE);
        let _ = ui.text_input_sized(other, second, SIZE);
    };
    both(&mut gui, &mut first, &mut second, &[preedit("に")]);
    gui.set_focus(Some(other));
    both(&mut gui, &mut first, &mut second, &[]);
    let moved = gui.ime_request().map(|r| r.session);
    anyhow::ensure!(moved != Some(request.session));
    both(&mut gui, &mut first, &mut second, &[commit("に")]);
    anyhow::ensure!((first.as_str(), second.as_str()) == ("", ""));
    // The window allows the IME afresh and typing works again.
    both(
        &mut gui,
        &mut first,
        &mut second,
        &[Event::Ime(ImeEvent::Enabled), preedit("ほ"), commit("本")],
    );
    anyhow::ensure!((first.as_str(), second.as_str()) == ("", "本"));

    // Disappearing, disabling and leaving the window drop it too.
    for case in 0..3 {
        let (mut gui, mut text, before) = focused("")?;
        let _ = frame(&mut gui, &mut text, &[preedit("に")]);
        match case {
            0 => gui.begin_frame(&[], 400, 200, 0.016),
            1 => {
                gui.begin_frame(&[], 400, 200, 0.016);
                let mut ui = gui.root();
                ui.set_enabled(false);
                let _ = ui.text_input_sized(id(), &mut text, SIZE);
            }
            _ => {
                let _ = frame(&mut gui, &mut text, &[Event::Focused { focused: false }]);
                let _ = frame(&mut gui, &mut text, &[Event::Focused { focused: true }]);
            }
        }
        let _ = frame(&mut gui, &mut text, &[commit("に")]);
        anyhow::ensure!(text.is_empty(), "case {case}");
        let _ = frame(&mut gui, &mut text, &[]);
        let after = gui.ime_request().map(|r| r.session);
        anyhow::ensure!(after != Some(before.session), "case {case}");
        // Keys are the application's again.
        anyhow::ensure!(frame(&mut gui, &mut text, &[key(Key::Enter)]).submitted);
    }
    Ok(())
}

#[test]
fn a_click_while_composing_drops_the_composition() -> anyhow::Result<()> {
    let (mut gui, mut text, before) = focused("")?;
    let _ = frame(&mut gui, &mut text, &[preedit("に")]);
    let at = (20.0, 13.0);
    let press = Event::MousePress {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        handled: false,
    };
    let release = Event::MouseRelease {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        handled: false,
    };
    let _ = frame(&mut gui, &mut text, &[press]);
    let _ = frame(&mut gui, &mut text, &[release]);
    anyhow::ensure!(text == "");
    let after = gui.ime_request().map(|r| r.session);
    anyhow::ensure!(after.is_some());
    anyhow::ensure!(after != Some(before.session));
    Ok(())
}

#[test]
fn number_fields_never_take_the_ime() -> anyhow::Result<()> {
    let mut gui = gui()?;
    let mut value = 1.0_f32;
    let field = Id::ROOT.with("n");
    let number = |gui: &mut Gui, value: &mut f32, events: &[Event]| {
        gui.begin_frame(events, 400, 200, 0.016);
        let mut ui = gui.root();
        ui.set_next_id("n");
        ui.drag_value_edit(value, 0.1, Range::new(0.0, 100.0), 0)
    };
    let response = number(&mut gui, &mut value, &[]);
    let at = response.response.rect.center().into();
    let click = |pressed| {
        if pressed {
            Event::MousePress {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                handled: false,
            }
        } else {
            Event::MouseRelease {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                handled: false,
            }
        }
    };
    let _ = number(&mut gui, &mut value, &[click(true)]);
    let _ = number(&mut gui, &mut value, &[click(false)]);
    let _ = number(&mut gui, &mut value, &[click(true)]);
    let _ = number(&mut gui, &mut value, &[click(false)]);
    let _ = number(&mut gui, &mut value, &[]);
    anyhow::ensure!(gui.wants_keyboard(), "{field:?} is not being typed into");
    anyhow::ensure!(gui.ime_request().is_none());
    let response = number(&mut gui, &mut value, &[preedit("42"), commit("42")]);
    anyhow::ensure!(!response.submitted);
    let response = number(&mut gui, &mut value, &[key(Key::Enter)]);
    anyhow::ensure!(value == 1.0, "IME text reached a number field");
    anyhow::ensure!(response.submitted, "Enter still commits the shown number");
    Ok(())
}

#[test]
fn the_candidate_area_follows_the_caret() -> anyhow::Result<()> {
    let (mut gui, mut text, empty) = focused("")?;
    let _ = frame(&mut gui, &mut text, &[preedit("にほん")]);
    let composing = gui.ime_request().map(|r| r.position);
    let (x, y) = composing.ok_or_else(|| anyhow::anyhow!("no request"))?;
    anyhow::ensure!(x > empty.position.0, "{x} is not after the preedit");
    anyhow::ensure!(y == empty.position.1);
    // The IME cursor moves inside the preedit.
    let start = Event::Ime(ImeEvent::Preedit {
        text: "にほん".into(),
        cursor: Some((0, 0)),
    });
    let _ = frame(&mut gui, &mut text, &[start]);
    anyhow::ensure!(gui.ime_request().map(|r| r.position) == Some(empty.position));
    // Offsets that split a character or overrun are tolerated.
    let broken = Event::Ime(ImeEvent::Preedit {
        text: "に".into(),
        cursor: Some((1, 99)),
    });
    let _ = frame(&mut gui, &mut text, &[broken]);
    anyhow::ensure!(gui.ime_request().is_some());

    // Long text scrolls so that the caret, and the candidates, stay in the field. Glyph
    // widths depend on the host's fonts, so positions come from measured text.
    let long = "長".repeat(80);
    let (mut gui, mut text, _) = focused(&long)?;
    let _ = frame(&mut gui, &mut text, &[preedit("末尾")]);
    let at = |gui: &Gui| gui.ime_request().map_or(f32::NAN, |r| r.position.0);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    // The caret after the preedit sits at the right edge.
    anyhow::ensure!(near(at(&gui), RIGHT - 1.0), "{}", at(&gui));
    // During conversion the IME cursor sits at the start of the preedit; the rest of
    // the preedit stays in view too, also when a candidate is longer.
    for converted in ["末尾".to_owned(), "末尾".repeat(3)] {
        let preedit = Event::Ime(ImeEvent::Preedit {
            text: converted.clone(),
            cursor: Some((0, 0)),
        });
        let _ = frame(&mut gui, &mut text, &[preedit]);
        let width = width(&mut gui, &format!("{long}{converted}")) - width(&mut gui, &long);
        anyhow::ensure!(
            width < RIGHT - LEFT,
            "the preedit must fit the field: {width}"
        );
        anyhow::ensure!(
            near(at(&gui), RIGHT - 1.0 - width),
            "{} with {width}",
            at(&gui)
        );
    }
    let _ = frame(&mut gui, &mut text, &[preedit(""), key(Key::Escape)]);
    Ok(())
}

#[test]
fn the_candidate_area_moves_with_the_field_and_leaves_with_it() -> anyhow::Result<()> {
    let (mut gui, mut text, top) = focused("")?;
    let placed = |gui: &mut Gui, text: &mut String, space: f32| {
        gui.begin_frame(&[], 400, 200, 0.016);
        gui.push_clip(Rect::new(0.0, 0.0, 400.0, 100.0));
        let mut ui = gui.root();
        ui.add_space(space);
        let _ = ui.text_input_sized(id(), text, SIZE);
        gui.pop_clip();
        gui.ime_request()
    };
    let lower = placed(&mut gui, &mut text, 40.0).ok_or_else(|| anyhow::anyhow!("none"))?;
    anyhow::ensure!(lower.position.1 >= top.position.1 + 40.0);
    // Scrolled out of its clip.
    anyhow::ensure!(placed(&mut gui, &mut text, 150.0).is_none());
    Ok(())
}

#[test]
fn only_the_echo_of_a_commit_is_dropped() -> anyhow::Result<()> {
    let echo = || Event::Text { text: "a".into() };
    for (batch, want) in [
        (vec![commit("a"), echo(), key(Key::A), echo()], "aa"),
        (vec![echo(), commit("a"), commit("a")], "aa"),
        (vec![commit("a"), echo(), echo()], "aa"),
    ] {
        let (mut gui, mut text, _) = focused("")?;
        let _ = frame(&mut gui, &mut text, &batch);
        anyhow::ensure!(text == want, "{batch:?} gave {text:?}");
    }
    Ok(())
}

fn select_all() -> Event {
    Event::KeyPress {
        key: Key::A,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        handled: false,
    }
}

#[test]
fn an_empty_or_control_commit_keeps_the_selection() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("値")?;
    let _ = frame(&mut gui, &mut text, &[select_all()]);
    let response = frame(&mut gui, &mut text, &[commit("")]);
    anyhow::ensure!(text == "値" && !response.changed);
    let _ = frame(&mut gui, &mut text, &[commit("\r")]);
    anyhow::ensure!(text == "値", "{text:?}");
    let _ = frame(&mut gui, &mut text, &[commit("x")]);
    anyhow::ensure!(text == "x", "the selection was lost: {text:?}");
    Ok(())
}

#[test]
fn a_dead_input_method_gives_back_escape() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("値")?;
    let _ = frame(&mut gui, &mut text, &[preedit("に")]);
    let _ = frame(&mut gui, &mut text, &[preedit(""), commit("\u{1b}")]);
    anyhow::ensure!(text == "値", "{text:?}");
    anyhow::ensure!(!gui.has_focus(id()), "Escape did not arrive");
    anyhow::ensure!(gui.composition(id()).is_none());
    Ok(())
}

#[test]
fn an_abandoned_composition_is_over_once_the_ime_starts_again() -> anyhow::Result<()> {
    let click = || Event::MousePress {
        button: MouseButton::Left,
        position: (20.0, 13.0),
        modifiers: Modifiers::default(),
        handled: false,
    };
    for restart in [Event::Ime(ImeEvent::Enabled), preedit("ほ")] {
        let (mut gui, mut text, _) = focused("")?;
        let _ = frame(&mut gui, &mut text, &[preedit("に")]);
        let _ = frame(&mut gui, &mut text, &[click()]);
        let _ = frame(&mut gui, &mut text, &[commit("に")]);
        anyhow::ensure!(text.is_empty(), "a late commit went in: {text:?}");
        let _ = frame(&mut gui, &mut text, &[restart.clone(), commit("本")]);
        anyhow::ensure!(text == "本", "{restart:?}: {text:?}");
    }
    Ok(())
}

#[test]
fn every_way_of_leaving_abandons_the_composition_once() -> anyhow::Result<()> {
    let session = |gui: &Gui| gui.ime_request().map(|r| r.session);
    // The window loses focus and has it back within one frame.
    let (mut gui, mut text, before) = focused("")?;
    let _ = frame(&mut gui, &mut text, &[preedit("に")]);
    let away = [
        Event::Focused { focused: false },
        Event::Focused { focused: true },
        commit("に"),
    ];
    let _ = frame(&mut gui, &mut text, &away);
    anyhow::ensure!(text.is_empty() && session(&gui) != Some(before.session));
    // The field is not drawn for a frame: nothing is left over when it returns.
    let (mut gui, mut text, before) = focused("")?;
    let _ = frame(&mut gui, &mut text, &[preedit("に")]);
    gui.begin_frame(&[], 400, 200, 0.016);
    let _ = frame(&mut gui, &mut text, &[]);
    anyhow::ensure!(gui.composition(id()).is_none(), "the preedit came back");
    anyhow::ensure!(session(&gui) != Some(before.session));
    // Focus moves to another field: the IME restarts once, not again a frame later.
    let (mut gui, mut first, _) = focused("")?;
    let other = Id::new("other");
    let mut second = String::new();
    let mut both = |gui: &mut Gui, events: &[Event]| {
        gui.begin_frame(events, 400, 200, 0.016);
        let mut ui = gui.root();
        let _ = ui.text_input_sized(id(), &mut first, SIZE);
        let _ = ui.text_input_sized(other, &mut second, SIZE);
    };
    both(&mut gui, &[preedit("に")]);
    gui.set_focus(Some(other));
    both(&mut gui, &[]);
    let moved = session(&gui);
    both(&mut gui, &[]);
    anyhow::ensure!(session(&gui) == moved, "restarted twice");
    Ok(())
}

#[test]
fn the_ime_cursor_counts_bytes() -> anyhow::Result<()> {
    let (mut gui, mut text, _) = focused("")?;
    let mut caret = |text_in: &str, byte: usize| {
        let event = Event::Ime(ImeEvent::Preedit {
            text: text_in.into(),
            cursor: Some((byte, byte)),
        });
        let _ = frame(&mut gui, &mut text, &[event]);
        gui.ime_request().map(|r| r.position.0)
    };
    let after_one = caret("に", 3);
    anyhow::ensure!(caret("にほん", 3) == after_one);
    anyhow::ensure!(caret("にほん", 9) != after_one);
    Ok(())
}

#[test]
fn a_field_that_lost_focus_shows_no_preedit() -> anyhow::Result<()> {
    // One context for drawing and reading back.
    let ctx = WgpuContext::new_blocking(None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = OffscreenTarget::new(&ctx, 400, 200, format);
    let drawn = |composing: bool| -> anyhow::Result<Vec<u8>> {
        let mut gui = Gui::new(&ctx, format);
        let mut text = String::from("値");
        gui.set_focus(Some(id()));
        let _ = frame(&mut gui, &mut text, &[]);
        if composing {
            let _ = frame(&mut gui, &mut text, &[preedit("にほんご")]);
        }
        gui.set_focus(None);
        let _ = frame(&mut gui, &mut text, &[]);
        target
            .target(&ctx)
            .clear(ClearState::color([0.0, 0.0, 0.0, 1.0]));
        let mut encoder = ctx.create_encoder(Some("ime preedit"));
        gui.render(&ctx, target.view(), &mut encoder)?;
        ctx.submit([encoder.finish()]);
        Ok(target.read_pixels(&ctx))
    };
    anyhow::ensure!(drawn(true)? == drawn(false)?);
    Ok(())
}

#[test]
fn a_scrolled_field_is_clicked_where_it_is_drawn() -> anyhow::Result<()> {
    let long = "a".repeat(80);
    let (mut gui, mut text, end) = focused(&long)?;
    anyhow::ensure!((end.position.0 - (RIGHT - 1.0)).abs() < 0.01, "{end:?}");
    let scroll = width(&mut gui, &long) + 1.0 - (RIGHT - LEFT);
    let at = (LEFT - scroll + width(&mut gui, &"a".repeat(70)), 13.0);
    let press = Event::MousePress {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        handled: false,
    };
    let release = Event::MouseRelease {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        handled: false,
    };
    let _ = frame(&mut gui, &mut text, &[press]);
    let _ = frame(&mut gui, &mut text, &[release]);
    let _ = frame(&mut gui, &mut text, &[Event::Text { text: "X".into() }]);
    anyhow::ensure!(text.find('X') == Some(70), "{:?}", text.find('X'));
    // Back at the start the field is no longer scrolled.
    let _ = frame(&mut gui, &mut text, &[key(Key::Home)]);
    let home = gui.ime_request().map(|r| r.position.0);
    anyhow::ensure!(home == Some(LEFT), "{home:?}");
    Ok(())
}

#[test]
fn the_window_and_the_gui_together_drop_one_echo() -> anyhow::Result<()> {
    let echo = || Event::Text { text: "a".into() };
    let (mut gui, mut text, request) = focused("")?;
    let mut window = WindowIme::default();
    drop(window.update(Some(request)));
    let mut pending = vec![commit("a"), echo(), key(Key::A), echo()];
    let events = window.take_events(&mut pending);
    let _ = frame(&mut gui, &mut text, &events);
    anyhow::ensure!(text == "aa", "{text:?}");
    Ok(())
}

/// Where the field sits in a body that follows its end.
#[derive(Clone, Copy, Debug)]
enum Holder {
    Body,
    /// An inner scroll area, whose own clip moves with the correction.
    Inner,
    /// A popup anchored to a row, which the correction places again.
    Popup,
}

/// One frame of a following panel, 100 high: `before` rows, the field, `after` rows.
fn following(
    gui: &mut Gui,
    state: &mut ScrollState,
    text: &mut String,
    holder: Holder,
    (before, after): (usize, usize),
    events: &[Event],
) -> (TextResponseSeen, Option<ImeRequest>) {
    let popup = Id::new("ime-popup");
    gui.begin_frame(events, 400, 100, 0.016);
    gui.set_open(popup, true);
    let mut seen = TextResponseSeen::default();
    let _ = gui.root().scroll_panel("ime", 0.0, 0.0, state, |_, ui| {
        ui.set_gap(0.0);
        for _ in 0..before {
            let _ = ui.allocate_row(20.0);
        }
        let mut field = |ui: &mut Ui<'_>| {
            seen.changed = ui.text_input_sized(id(), text, SIZE).changed;
        };
        match holder {
            Holder::Body => field(ui),
            Holder::Inner => ui.scroll_area("inner", Some(30.0), field),
            Holder::Popup => {
                let anchor = ui.allocate_row(20.0);
                ui.popup(popup, anchor, Vec2::new(200.0, 40.0), field);
            }
        }
        for _ in 0..after {
            let _ = ui.allocate_row(20.0);
        }
    });
    (seen, gui.ime_request())
}

#[derive(Default)]
struct TextResponseSeen {
    changed: bool,
}

#[test]
fn a_scroll_correction_moves_the_candidate_area_with_the_field() -> anyhow::Result<()> {
    for holder in [Holder::Body, Holder::Inner, Holder::Popup] {
        // Rows added above push the field below the viewport until it is corrected back;
        // a row added below moves it up while it stays visible.
        for (before, after) in [((10, 0), (11, 0)), ((10, 0), (10, 1))] {
            let mut gui = gui()?;
            let mut state = ScrollState::following_end();
            let mut text = String::new();
            gui.set_focus(Some(id()));
            for _ in 0..2 {
                let _ = following(&mut gui, &mut state, &mut text, holder, before, &[]);
            }
            let compose = [preedit("に")];
            let (_, start) = following(&mut gui, &mut state, &mut text, holder, before, &compose);
            let (_, moved) = following(&mut gui, &mut state, &mut text, holder, after, &[]);
            let (_, settled) = following(&mut gui, &mut state, &mut text, holder, after, &[]);
            let start = start.ok_or_else(|| anyhow::anyhow!("{holder:?}: not visible"))?;
            anyhow::ensure!(
                moved.zip(settled).is_some_and(|(a, b)| {
                    (a.position.0 - b.position.0).abs() < 0.01
                        && (a.position.1 - b.position.1).abs() < 0.01
                }),
                "{holder:?} {before:?} -> {after:?}: {moved:?}, then {settled:?}"
            );
            anyhow::ensure!(moved.map(|r| r.session) == Some(start.session));
            // The composition was not interrupted.
            let commit = [commit("に")];
            let (seen, _) = following(&mut gui, &mut state, &mut text, holder, after, &commit);
            anyhow::ensure!(seen.changed && text == "に", "{holder:?}: {text:?}");
        }
    }
    Ok(())
}

#[test]
fn a_field_corrected_out_of_view_asks_for_no_ime() -> anyhow::Result<()> {
    for holder in [Holder::Body, Holder::Inner] {
        let mut gui = gui()?;
        let mut state = ScrollState::following_end();
        let mut text = String::new();
        gui.set_focus(Some(id()));
        for _ in 0..2 {
            let _ = following(&mut gui, &mut state, &mut text, holder, (10, 0), &[]);
        }
        anyhow::ensure!(gui.ime_request().is_some(), "{holder:?}");
        let (_, gone) = following(&mut gui, &mut state, &mut text, holder, (10, 20), &[]);
        anyhow::ensure!(gone.is_none(), "{holder:?}: {gone:?}");
    }
    Ok(())
}
