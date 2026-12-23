//! The composition of the focused text field.

use super::{Gui, Id, Rect};
use crate::window::event::{Event, ImeEvent};
use crate::window::{drop_echoes, ImeFilter, ImeRequest};

#[derive(Default)]
pub(super) struct ImeState {
    filter: ImeFilter,
    composition: Option<Composition>,
    /// The field that asked for the IME this frame.
    request: Option<(Id, ImeRequest)>,
    /// The field that asked last frame: the only one a commit may go into.
    owner: Option<Id>,
    /// Counts abandoned compositions, so that the window restarts the IME.
    generation: u64,
    /// A composition was abandoned and the IME has not started over yet.
    stale: bool,
    window_lost: bool,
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
        self.ime.request.map(|(_, request)| request)
    }

    /// Track composition and drop the input that is not the widgets' to see.
    pub(super) fn begin_ime(&mut self, events: &mut Vec<Event>) {
        let ime = &mut self.ime;
        ime.owner = ime.request.take().map(|(id, _)| id);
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
        ime.request = Some((id, request));
    }
}
