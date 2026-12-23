//! Controls a first-time user relies on.

use super::{Gui, TextStyle};
use crate::WgpuContext;

fn gui() -> anyhow::Result<Gui> {
    let ctx = WgpuContext::new_blocking(None)?;
    Ok(Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm))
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
