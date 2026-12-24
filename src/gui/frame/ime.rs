//! The composition of the focused text field.

use glam::Vec2;

use super::{Gui, Id, Rect};
#[cfg(test)]
use super::{LAYER_BASE, LAYER_POPUP};
use crate::window::event::{Event, ImeEvent};
use crate::window::{drop_echoes, ImeFilter, ImeRequest};

#[derive(Default)]
pub(super) struct ImeState {
    filter: ImeFilter,
    composition: Option<Composition>,
    /// The field that asked for the IME this frame.
    request: Option<Asked>,
    /// The field that asked last frame: the only one a commit may go into.
    owner: Option<Id>,
    /// Counts abandoned compositions, so that the window restarts the IME.
    generation: u64,
    /// A composition was abandoned and the IME has not started over yet.
    stale: bool,
    window_lost: bool,
}

/// A request as recorded while its field was built. A measured scroll region moves
/// what it painted afterwards, and the request with it.
struct Asked {
    id: Id,
    request: ImeRequest,
    /// What the field's paint is clipped to; `None` is the window.
    clip: Option<Rect>,
    layer: usize,
    /// The deferred popup, by index, that owns the field's paint.
    popup: Option<usize>,
}

/// A clip as the renderers store it, `[x0, y0, x1, y1]`.
pub(super) fn bounds_rect([x0, y0, x1, y1]: [f32; 4]) -> Rect {
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

impl Asked {
    /// Whether the caret is on screen.
    fn visible(&self, window: Vec2) -> bool {
        let caret = Vec2::new(
            self.request.position.0,
            self.request.position.1 + self.request.size.1 * 0.5,
        );
        Rect::from_min_size(Vec2::ZERO, window).contains(caret)
            && self.clip.is_none_or(|clip| clip.contains(caret))
    }
}

struct Composition {
    owner: Id,
    text: String,
    cursor: Option<(usize, usize)>,
}

impl ImeState {
    fn abandon(&mut self) {
        if self.composition.take().is_some() {
            self.generation += 1;
            self.stale = true;
            self.filter.reset();
        }
    }
}

impl Gui {
    /// The IME request of the focused text field built this frame. Hand it to
    /// `FrameOutput::ime` after building the UI.
    pub fn ime_request(&self) -> Option<ImeRequest> {
        self.ime
            .request
            .as_ref()
            .filter(|asked| asked.visible(self.size))
            .map(|asked| asked.request)
    }

    /// Whether a field has asked, visible or not.
    pub(super) fn ime_asked(&self) -> bool {
        self.ime.request.is_some()
    }

    /// The popup at `index` took over the paint of a field that asked inside it.
    pub(super) fn give_ime_to_popup(&mut self, index: usize) {
        if let Some(asked) = &mut self.ime.request {
            asked.popup = Some(index);
        }
    }

    /// Follow paint that moved by `offset` and was then clipped to `enclosing`.
    /// `popup` names a deferred popup; without one the paint is `layer`'s body.
    pub(super) fn move_ime(
        &mut self,
        layer: usize,
        popup: Option<usize>,
        offset: Vec2,
        enclosing: Option<Rect>,
    ) {
        let Some(asked) = &mut self.ime.request else {
            return;
        };
        if asked.popup != popup || (popup.is_none() && asked.layer != layer) {
            return;
        }
        asked.request.position.0 += offset.x;
        asked.request.position.1 += offset.y;
        asked.clip = match (asked.clip.map(|clip| clip.translate(offset)), enclosing) {
            (Some(clip), Some(outer)) => Some(clip.intersect(&outer)),
            (clip, outer) => clip.or(outer),
        };
    }

    /// Track composition and drop the input that is not the widgets' to see.
    pub(super) fn begin_ime(&mut self, events: &mut Vec<Event>) {
        let window = self.size;
        let ime = &mut self.ime;
        ime.owner = ime
            .request
            .take()
            .filter(|asked| asked.visible(window))
            .map(|asked| asked.id);
        ime.filter.frame(events, ime.owner.is_some());
        if ime.owner.is_some() {
            drop_echoes(events);
        }
        if ime
            .composition
            .as_ref()
            .is_some_and(|composition| Some(composition.owner) != ime.owner)
        {
            ime.abandon();
        }
        events.retain(|event| {
            match event {
                Event::Ime(ImeEvent::Enabled) => ime.stale = false,
                Event::Ime(ImeEvent::Disabled) => ime.composition = None,
                Event::Ime(ImeEvent::Preedit { text, cursor }) => {
                    ime.composition = ime.owner.filter(|_| !text.is_empty()).map(|owner| {
                        ime.stale = false;
                        Composition {
                            owner,
                            text: text.clone(),
                            cursor: *cursor,
                        }
                    });
                }
                Event::Ime(ImeEvent::Commit(_)) => {
                    ime.composition = None;
                    return !ime.stale;
                }
                Event::MousePress { .. } => ime.abandon(),
                Event::Focused { focused } => {
                    ime.window_lost = !focused;
                    if !focused {
                        ime.abandon();
                    }
                }
                _ => {}
            }
            true
        });
    }

    /// Whether a commit this frame belongs to the field `id`.
    pub(super) fn takes_commit(&self, id: Id) -> bool {
        self.ime.owner == Some(id)
    }

    /// The unfinished text of the field `id` and the IME's cursor in it.
    pub(crate) fn composition(&self, id: Id) -> Option<(String, Option<(usize, usize)>)> {
        self.ime
            .composition
            .as_ref()
            .filter(|composition| composition.owner == id)
            .map(|composition| (composition.text.clone(), composition.cursor))
    }

    /// Allow the IME for the focused field `id`, whose caret is at `caret`.
    pub(crate) fn request_ime(&mut self, id: Id, caret: Rect) {
        let layer = self.layer;
        let clip = if self.paint_is_deferred() {
            self.layers[layer].current_clip_bounds().map(bounds_rect)
        } else {
            Some(self.clip_rect())
        };
        let ime = &mut self.ime;
        if ime.window_lost {
            return;
        }
        if ime.composition.as_ref().is_some_and(|c| c.owner != id) {
            ime.abandon();
        }
        let request = ImeRequest {
            position: (caret.min.x, caret.min.y),
            size: (caret.width(), caret.height()),
            session: Id::new((id, ime.generation)).value(),
        };
        ime.request = Some(Asked {
            id,
            request,
            clip,
            layer,
            popup: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WgpuContext;

    const CARET: Rect = Rect {
        min: Vec2::new(10.0, 20.0),
        max: Vec2::new(11.0, 34.0),
    };

    /// A GUI in a 400 x 200 window whose one field has asked.
    fn asked() -> anyhow::Result<Gui> {
        let ctx = WgpuContext::new_blocking(None)?;
        let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
        gui.begin_frame(&[], 400, 200, 0.016);
        gui.request_ime(Id::new("field"), CARET);
        Ok(gui)
    }

    fn position(gui: &Gui) -> Option<(f32, f32)> {
        gui.ime_request().map(|request| request.position)
    }

    #[test]
    fn a_request_older_than_a_paint_scope_does_not_move_with_it() -> anyhow::Result<()> {
        let mut gui = asked()?;
        let scope = gui.begin_paint_scope();
        gui.end_paint_scope(scope, Vec2::new(5.0, 7.0));
        anyhow::ensure!(position(&gui) == Some((10.0, 20.0)), "{:?}", position(&gui));
        // One made inside the scope does.
        let ctx = WgpuContext::new_blocking(None)?;
        let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
        gui.begin_frame(&[], 400, 200, 0.016);
        let scope = gui.begin_paint_scope();
        gui.request_ime(Id::new("field"), CARET);
        gui.end_paint_scope(scope, Vec2::new(5.0, 7.0));
        anyhow::ensure!(position(&gui) == Some((15.0, 27.0)), "{:?}", position(&gui));
        Ok(())
    }

    #[test]
    fn only_the_paint_that_holds_the_request_moves_it() -> anyhow::Result<()> {
        let by = Vec2::new(5.0, 7.0);
        let still = Some((10.0, 20.0));
        let moved = Some((15.0, 27.0));
        let mut gui = asked()?;
        gui.move_ime(LAYER_POPUP, None, by, None);
        anyhow::ensure!(position(&gui) == still, "another layer");
        gui.move_ime(LAYER_BASE, Some(0), by, None);
        anyhow::ensure!(position(&gui) == still, "a popup");
        gui.move_ime(LAYER_BASE, None, by, None);
        anyhow::ensure!(position(&gui) == moved, "its own layer");

        let mut gui = asked()?;
        gui.give_ime_to_popup(1);
        gui.move_ime(LAYER_BASE, None, by, None);
        anyhow::ensure!(position(&gui) == still, "the body under the popup");
        gui.move_ime(LAYER_POPUP, Some(0), by, None);
        anyhow::ensure!(position(&gui) == still, "another popup");
        gui.move_ime(LAYER_POPUP, Some(1), by, None);
        anyhow::ensure!(position(&gui) == moved, "its popup");
        Ok(())
    }

    #[test]
    fn the_enclosing_clip_stays_where_it_is() -> anyhow::Result<()> {
        // The field's own clip moves with it; the one around the moved paint does not.
        let own = Rect::new(0.0, 0.0, 400.0, 40.0);
        for (outer, shown) in [
            (Rect::new(0.0, 0.0, 400.0, 100.0), true),
            (Rect::new(0.0, 0.0, 400.0, 50.0), false),
        ] {
            let ctx = WgpuContext::new_blocking(None)?;
            let mut gui = Gui::new(&ctx, wgpu::TextureFormat::Rgba8Unorm);
            gui.begin_frame(&[], 400, 200, 0.016);
            gui.push_clip(own);
            gui.request_ime(Id::new("field"), CARET);
            gui.pop_clip();
            gui.move_ime(LAYER_BASE, None, Vec2::new(0.0, 40.0), Some(outer));
            anyhow::ensure!(gui.ime_request().is_some() == shown, "{outer:?}");
        }
        Ok(())
    }

    #[test]
    fn a_caret_outside_the_window_asks_for_no_ime() -> anyhow::Result<()> {
        for offset in [
            Vec2::new(-20.0, 0.0),
            Vec2::new(400.0, 0.0),
            Vec2::new(0.0, -40.0),
            Vec2::new(0.0, 200.0),
        ] {
            let mut gui = asked()?;
            gui.move_ime(LAYER_BASE, None, offset, None);
            // Its own clip moved along, so only the window is left to hide it.
            anyhow::ensure!(gui.ime_request().is_none(), "{offset}");
        }
        Ok(())
    }
}
