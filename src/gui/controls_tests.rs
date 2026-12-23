//! Controls a first-time user relies on.

use glam::Vec2;

use super::{Gui, TextStyle};
use crate::{
    window::event::{Event, Modifiers, MouseButton},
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
