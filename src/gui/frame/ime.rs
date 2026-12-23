//! The composition of the focused text field.

use glam::Vec2;

use super::{Gui, Id, Rect};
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
