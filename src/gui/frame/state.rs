use super::{Gui, Id, ModalDismissal, ModalPolicy, Rect, Vec2};

impl Gui {
    // ----- popups / modals -----------------------------------------------------------

    /// Whether the popup `id` is open.
    pub fn is_open(&self, id: Id) -> bool {
        self.open.get(&id).copied().unwrap_or(false)
    }

    /// Whether the popup `id` was open when this frame began (before outside clicks
    /// closed it). Toggle logic uses this so one press does not close-then-reopen.
    pub fn was_open(&self, id: Id) -> bool {
        self.open_prev.get(&id).copied().unwrap_or(false)
    }

    /// Open or close the popup `id`.
    pub fn set_open(&mut self, id: Id, open: bool) {
        if open {
            let _ = self.open.insert(id, true);
        } else {
            let _ = self.open.remove(&id);
        }
    }

    /// Close every popup.
    pub fn close_popups(&mut self) {
        self.open.clear();
    }

    /// Register the rect of an open popup this frame (clicks outside close it; widgets
    /// inside stay interactive while others are blocked).
    pub fn register_popup(&mut self, rect: Rect) {
        self.popups.push(rect);
    }

    /// Whether any popup is open (blocking the base layer).
    pub fn any_popup_open(&self) -> bool {
        !self.popups_prev.is_empty() || !self.open.is_empty()
    }

    /// The open modal, if any.
    pub fn modal(&self) -> Option<Id> {
        self.modal
    }

    /// Open (`Some`) or close (`None`) the modal.
    pub fn set_modal(&mut self, id: Option<Id>) {
        if let Some(id) = id {
            self.open_modal(id, ModalPolicy::Dismiss);
        } else {
            if self.modal.take().is_some() {
                self.modal_blocked_frame = true;
                self.focus = None;
                self.focus_next = None;
                self.active = None;
            }
            self.modal_rect = None;
        }
    }

    /// Open a modal or update its policy without reopening it. A different modal
    /// releases the old pointer and keyboard capture.
    pub fn open_modal(&mut self, id: Id, policy: ModalPolicy) {
        if self.modal != Some(id) {
            self.focus = None;
            self.focus_next = None;
            self.text_input.cancel();
            self.active = None;
            self.open.clear();
            self.modal_rect = None;
            self.modal_dismissal = None;
        }
        self.modal = Some(id);
        self.modal_policy = policy;
    }

    /// Consume this frame's dismissal request for `id`, if any.
    pub fn modal_dismissal(&mut self, id: Id) -> Option<ModalDismissal> {
        match self.modal_dismissal {
            Some((owner, reason)) if owner == id => {
                self.modal_dismissal = None;
                Some(reason)
            }
            Some(_) | None => None,
        }
    }

    pub(crate) fn register_modal_rect(&mut self, rect: Rect) {
        self.modal_rect = Some(rect);
        self.register_popup(rect);
    }

    pub(super) fn dismiss_modal(&mut self, reason: ModalDismissal) {
        let Some(id) = self.modal else { return };
        match self.modal_policy {
            ModalPolicy::Dismiss => {
                self.set_modal(None);
                self.modal_dismissal = Some((id, reason));
            }
            ModalPolicy::Request => self.modal_dismissal = Some((id, reason)),
            ModalPolicy::Locked => {}
        }
        self.modal_blocked_frame = true;
    }

    // ----- persistent state -----------------------------------------------------------

    /// Scalar state (scroll offsets, drag origins).
    pub fn scalar(&self, id: Id) -> f32 {
        self.scalars.get(&id).copied().unwrap_or(0.0)
    }

    /// Set scalar state.
    pub fn set_scalar(&mut self, id: Id, value: f32) {
        let _ = self.scalars.insert(id, value);
    }

    /// Caret state (text fields).
    pub fn text_cursor(&self, id: Id) -> Option<usize> {
        self.cursors.get(&id).copied()
    }

    /// Set caret state.
    pub fn set_text_cursor(&mut self, id: Id, value: usize) {
        let _ = self.cursors.insert(id, value);
        let _ = self.text_anchors.insert(id, value);
    }

    /// Select all `len` characters of the field `id`.
    pub(crate) fn select_all_text(&mut self, id: Id, len: usize) {
        let _ = self.cursors.insert(id, len);
        let _ = self.text_anchors.insert(id, 0);
    }

    pub(crate) fn text_edit(&self, id: Id, len: usize) -> super::super::text_edit::TextEdit {
        let cursor = self.text_cursor(id).unwrap_or(len).min(len);
        super::super::text_edit::TextEdit {
            cursor,
            anchor: self
                .text_anchors
                .get(&id)
                .copied()
                .unwrap_or(cursor)
                .min(len),
        }
    }

    pub(crate) fn edit_text(
        &mut self,
        id: Id,
        text: &mut String,
        state: &mut super::super::text_edit::TextEdit,
        keys: Option<core::ops::Range<usize>>,
    ) -> (bool, bool) {
        let takes_commit = self.takes_commit(id);
        let result = match keys {
            Some(keys) => self.text_input.edit(keys, text, state, takes_commit),
            None => (false, false),
        };
        let _ = self.cursors.insert(id, state.cursor);
        let _ = self.text_anchors.insert(id, state.anchor);
        result
    }

    /// The keys a click of this frame has since taken the focus from `id` with, and
    /// those of the field that has the focus.
    pub(crate) fn keys_before_click(&self, id: Id) -> core::ops::Range<usize> {
        self.text_input.before_click(id)
    }

    pub(crate) fn keys_after_click(&self, id: Id) -> core::ops::Range<usize> {
        self.text_input.after_click(id)
    }

    /// String state (a field's edit buffer).
    pub fn string(&self, id: Id) -> Option<&String> {
        self.strings.get(&id)
    }

    /// Set string state.
    pub fn set_string(&mut self, id: Id, value: Option<String>) {
        if let Some(v) = value {
            drop(self.strings.insert(id, v));
        } else {
            drop(self.strings.remove(&id));
            let _ = self.tabbed_away.remove(&id);
        }
    }

    /// Vector state (drag origins, panel positions).
    pub fn vec2(&self, id: Id) -> Option<Vec2> {
        self.vec2s.get(&id).copied()
    }

    /// Set vector state.
    pub fn set_vec2(&mut self, id: Id, value: Option<Vec2>) {
        match value {
            Some(v) => {
                let _ = self.vec2s.insert(id, v);
            }
            None => {
                let _ = self.vec2s.remove(&id);
            }
        }
    }
}
