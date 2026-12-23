//! Composing into text fields through injected IME events.

use glam::Vec2;

use super::{Gui, Id, Range, Rect, TextResponse, TextStyle};
use crate::{
    window::event::{Event, ImeEvent, Key, Modifiers, MouseButton},
    window::ImeRequest,
    WgpuContext,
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
