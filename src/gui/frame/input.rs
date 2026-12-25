use super::{
    button_index, Cursor, Event, Gui, Id, Key, ModalDismissal, MouseButton, Rect, Vec2,
    DOUBLE_CLICK, DRAFT_GRACE, LAYER_BASE, LAYER_POPUP,
};

impl Gui {
    // ----- frame lifecycle ------------------------------------------------------------

    /// Ingest input and reset per-frame state. Call once per frame before building UI.
    pub fn begin_frame(&mut self, events: &[Event], width: u32, height: u32, dt: f32) {
        let mut events = events.to_vec();
        self.begin_ime(&mut events);
        let events = events.as_slice();
        self.expire_pending_input(events);
        self.size = Vec2::new(width.max(1) as f32, height.max(1) as f32);
        self.dt = dt;
        self.time += dt;
        self.frame += 1;
        self.pressed = [false; 3];
        // The button came up last frame and nothing took the release. A capture taken by
        // hand since that frame began may be for the press that comes now.
        let taken_by_hand = core::mem::take(&mut self.taken_by_hand);
        let over = !taken_by_hand && self.released[0] && !self.down[0];
        self.released = [false; 3];
        self.press_claimed = [false; 3];
        for (origin, down) in self.press_origin.iter_mut().zip(self.down) {
            if !down {
                *origin = None;
            }
        }
        self.scroll = Vec2::ZERO;
        self.keys.clear();
        self.typed.clear();
        self.mouse_delta = Vec2::ZERO;
        self.double_click = false;
        self.modal_dismissal = None;
        self.modal_blocked_frame = false;

        // A press is a widget's only while the widget is there to take it, every frame.
        if self.active.is_some() && self.active == self.active_widget && !self.active_seen {
            self.active = None;
            self.press_spent = true;
        }
        self.active_seen = false;
        if over {
            self.active = None;
            self.active_widget = None;
        }

        for event in events {
            match event {
                Event::MouseMotion {
                    position, delta, ..
                } => {
                    self.mouse = Vec2::new(position.0, position.1);
                    self.mouse_delta += Vec2::new(delta.0, delta.1);
                }
                Event::MousePress {
                    button, position, ..
                } => {
                    self.mouse = Vec2::new(position.0, position.1);
                    let i = button_index(*button);
                    self.down[i] = true;
                    self.pressed[i] = true;
                    self.press_origin[i] = Some(self.mouse);
                    if i == 0 {
                        let now = self.time;
                        let is_double = self.last_click.is_some_and(|(t, p)| {
                            now - t < DOUBLE_CLICK && (p - self.mouse).length() < 4.0
                        });
                        if is_double {
                            self.double_click = true;
                            self.last_click = None;
                        } else {
                            self.last_click = Some((now, self.mouse));
                        }
                    }
                }
                Event::MouseRelease {
                    button, position, ..
                } => {
                    self.mouse = Vec2::new(position.0, position.1);
                    let i = button_index(*button);
                    self.down[i] = false;
                    self.released[i] = true;
                }
                Event::MouseWheel {
                    delta, position, ..
                } => {
                    self.mouse = Vec2::new(position.0, position.1);
                    self.scroll += Vec2::new(delta.0, delta.1);
                }
                Event::KeyPress { key, .. } => {
                    self.keys.push(*key);
                    let _ = self.keys_down.insert(*key);
                }
                Event::KeyRelease { key, .. } => {
                    let _ = self.keys_down.remove(key);
                }
                Event::Text { text } => self.typed.push_str(text),
                Event::Focused { focused } => {
                    if !focused || !self.window_focused {
                        // Cancel the old gesture rather than completing a click. In
                        // particular, a release while unfocused may never reach us.
                        self.down = [false; 3];
                        self.pressed = [false; 3];
                        self.released = [false; 3];
                        self.press_origin = [None; 3];
                        self.active = None;
                        self.double_click = false;
                        self.last_click = None;
                        self.keys_down.clear();
                    }
                    self.window_focused = *focused;
                }
                Event::Ime(_) | Event::Resize { .. } | Event::CloseRequested => {}
            }
        }

        // Popups: a press outside every popup closes them all (a widget that toggles its
        // own popup looks at `open_prev` so the same press does not re-open it).
        self.popups_prev = core::mem::take(&mut self.popups);
        self.pointer_over_popup_prev = self.popups_prev.iter().any(|r| r.contains(self.mouse));
        self.open_prev.clone_from(&self.open);
        let press_over_popup = self.press_origin[0]
            .is_some_and(|at| self.popups_prev.iter().any(|rect| rect.contains(at)));
        if self.pressed[0] && !press_over_popup && self.modal.is_none() {
            self.open.clear();
        }
        if self.pressed[0]
            && self.press_origin[0]
                .is_some_and(|at| self.modal_rect.is_some_and(|rect| !rect.contains(at)))
        {
            self.dismiss_modal(ModalDismissal::OutsideClick);
        }
        // A popup inside a modal gets the first Escape; a policy owns modal dismissal.
        if self.keys.contains(&Key::Escape) {
            if self.open.is_empty() {
                self.dismiss_modal(ModalDismissal::Escape);
            } else {
                self.open.clear();
            }
        }

        // Keys typed before a click that uncovers a field were typed while it was covered.
        let uncovered = self.pressed[0]
            && (self.modal_blocked_frame
                || !press_over_popup
                    && (!self.popups_prev.is_empty()
                        || self
                            .open_prev
                            .keys()
                            .any(|id| !self.open_kept.contains_key(id))));

        // What stayed open after last frame's press and Escape were dealt with.
        core::mem::swap(&mut self.open_before, &mut self.open_kept);
        self.open_kept.clone_from(&self.open);

        if let Some(id) = self.focus_next.take() {
            self.focus = Some(id);
        }
        let held_focus = self.focus;
        self.focus_idle = false;
        if self.pressed[0] {
            // A press anywhere defocuses; the field under the pointer re-claims focus.
            self.focus = None;
        }
        self.route_keys(events, held_focus, uncovered);
        // A capture ends on the release frame *after* widgets have seen it (so a click can
        // complete); anything still active with the button up is stale.
        if !self.down[0] && !self.released[0] {
            self.active = None;
            self.active_widget = None;
        }
        if self.pressed[0] || (!self.down[0] && !self.released[0]) {
            self.press_spent = false;
        }
        self.hover = None;
        self.wants_pointer = self.active.is_some() || self.press_spent;
        self.wants_keyboard = false;
        self.tooltip = None;
        self.cursor = Cursor::Default;
        self.layer = LAYER_BASE;
        self.clip.clear();
        self.paint_scopes.clear();
        self.anchored_popups.clear();

        for l in &mut self.layers {
            l.finish();
        }
        self.text.begin_frame();
    }

    /// Send this frame's keys on their way. The Tabs of the last frame are given their
    /// fields, now that its fields are known, and the focus goes on by one of them.
    fn route_keys(&mut self, events: &[Event], held_focus: Option<Id>, uncovered: bool) {
        core::mem::swap(&mut self.tab_stops, &mut self.tab_stops_prev);
        self.tab_stops.clear();
        self.tab_arrived = None;
        self.merge_tab_order();
        let mut from = self.text_input.last_target().or(self.focus);
        for (backward, values) in self.text_input.take_tabs() {
            // With nowhere to go, nothing behind the Tab has a field.
            let Some(to) = self.next_tab_stop(from, backward) else {
                break;
            };
            // Noted here, not by the field: it may not be built, or not take input.
            if let Some(left) = from.filter(|&left| left != to) {
                if self.strings.contains_key(&left) {
                    let _ = self.tabbed_away.insert(left);
                }
            }
            self.text_input.push(to, values);
            from = Some(to);
        }
        // A value does not outlast a frame in which its field takes no input.
        let stops = &self.tab_stops_prev;
        self.text_input
            .drop_queued(|id| stops.contains(&(id, true)));
        self.text_input.update(events);
        self.text_input.belongs_to(held_focus);
        if uncovered {
            self.text_input.drop_before_click();
        }
        if let Some(to) = self.text_input.next() {
            if self.focus != Some(to) {
                self.focus = Some(to);
                self.tab_arrived = Some(to);
            }
        }
    }

    /// Bring the Tab order up to date with the fields last built. One that is missing
    /// stays in its place for [`DRAFT_GRACE`], or for as long as it has the focus, so
    /// that Tab goes on from there and passes no field over once it is back.
    fn merge_tab_order(&mut self) {
        let time = self.time;
        let stops = &self.tab_stops_prev;
        let mut order: Vec<(Id, f32)> = stops.iter().map(|&(id, _)| (id, time)).collect();
        let mut at = 0;
        for &(id, seen) in &self.tab_order {
            if let Some(i) = order.iter().position(|&(other, _)| other == id) {
                at = i + 1;
            } else if time - seen <= DRAFT_GRACE || self.focus == Some(id) {
                order.insert(at, (id, seen));
                at += 1;
            }
        }
        self.tab_order = order;
    }

    /// Where Tab goes from the field `from`.
    fn next_tab_stop(&self, from: Option<Id>, backward: bool) -> Option<Id> {
        let stops = &self.tab_stops_prev;
        let order = &self.tab_order;
        let len = order.len();
        let is_stop = |id: &Id| stops.iter().any(|(stop, _)| stop == id);
        match from.and_then(|id| order.iter().position(|&(other, _)| other == id)) {
            Some(at) => (1..=len)
                .map(|step| if backward { len - step } else { step })
                .map(|step| order[(at + step) % len].0)
                .find(is_stop),
            None if backward => stops.last().map(|&(id, _)| id),
            None => stops.first().map(|&(id, _)| id),
        }
    }

    /// Before this frame's input. A Tab still moves the focus, but what was typed
    /// behind it does not wait through a spell without the window.
    fn expire_pending_input(&mut self, events: &[Event]) {
        // Losing the window now, as opposed to having been without it.
        let mut lost = false;
        for event in events {
            if let Event::Focused { focused } = event {
                lost |= !focused;
                self.window_away = !focused;
            }
        }
        self.window_lost = lost || self.window_away;
        if lost {
            self.focus_next = None;
        }
        // Bookkeeping of fields that are gone. A draft keeps its own.
        let (frame, time, strings) = (self.frame, self.time, &self.strings);
        let keep = |id: &Id, (f, t): &mut (u64, f32)| {
            frame - *f <= 1 || time - *t <= DRAFT_GRACE || strings.contains_key(id)
        };
        self.fields_drawn.retain(keep);
        self.fields_enabled.retain(keep);
    }

    /// Note that the input field `id` is drawn. Returns whether it takes input, or did
    /// so within [`DRAFT_GRACE`]: such a field stays in the Tab order, so that a host
    /// disabling it for a moment does not send Tab, and what follows it, elsewhere.
    pub(crate) fn field_usable(&mut self, id: Id, enabled: bool) -> bool {
        let (frame, time) = (self.frame, self.time);
        if enabled {
            let _ = self.fields_enabled.insert(id, (frame, time));
        }
        self.fields_enabled
            .get(&id)
            .is_some_and(|&(f, t)| frame - f <= 1 || time - t <= DRAFT_GRACE)
    }

    #[cfg(test)]
    pub(crate) fn fields_kept(&self) -> usize {
        self.fields_drawn.len() + self.fields_enabled.len()
    }

    /// Whether the window was in the background for any part of this frame.
    pub(crate) fn window_lost(&self) -> bool {
        self.window_lost
    }

    /// Note that the number field `id` is drawn this frame, taking input or not. Returns
    /// whether it had taken input, and whether it had been drawn, last frame or within
    /// [`DRAFT_GRACE`]; and whether it missed any frame since it was last drawn. Judged
    /// before this frame counts, so that coming back does not look like never having
    /// left.
    pub(crate) fn field_drawn(&mut self, id: Id, enabled: bool) -> (bool, bool, bool) {
        let (frame, time) = (self.frame, self.time);
        let recent = |seen: Option<&(u64, f32)>| {
            seen.is_some_and(|&(f, t)| frame - f <= 1 || time - t <= DRAFT_GRACE)
        };
        let was_enabled = recent(self.fields_enabled.get(&id));
        let was_drawn = recent(self.fields_drawn.get(&id));
        let missed = self
            .fields_drawn
            .get(&id)
            .is_some_and(|&(f, _)| frame - f > 1);
        let _ = self.fields_drawn.insert(id, (frame, time));
        if enabled {
            let _ = self.fields_enabled.insert(id, (frame, time));
        }
        (was_enabled, was_drawn, missed)
    }

    /// Whether characters are being entered this frame, deferred ones included.
    pub(crate) fn entering_text(&self, id: Id) -> bool {
        self.text_input.has_text(id, self.has_focus(id))
    }

    /// Whether this frame's Escape is one the field `id` may act on.
    pub(crate) fn escapes(&self, id: Id) -> bool {
        self.key_pressed(Key::Escape) && !self.text_input.escaped_elsewhere(id)
    }

    /// The focused field takes no input this frame: the keyboard is not claimed for it.
    pub(crate) fn idle_focus(&mut self, id: Id) {
        self.focus_idle |= self.has_focus(id);
    }

    /// Whether Tab gave the field `id` the focus this frame (`id` as the field itself
    /// reports it: the edit id of a number field).
    pub fn number_field_opened_by_tab(&self, id: Id) -> bool {
        self.tab_arrived(id.with("edit"))
    }

    /// Offer an input field to Tab navigation. Hidden fields and fields behind a popup
    /// or modal are left out.
    pub(crate) fn tab_stop(&mut self, id: Id, rect: Rect, takes_input: bool) {
        let open =
            !self.keys_blocked() && (self.layer == LAYER_POPUP || self.popups_prev.is_empty());
        if open && self.clip_rect().contains(rect.center()) {
            self.tab_stops.push((id, takes_input));
        }
    }

    /// Whether Tab is about to take focus from the field `id` to another one.
    pub(crate) fn tab_leaving(&self, id: Id) -> bool {
        self.focus == Some(id)
            && self.text_input.tab_follows()
            && self.tab_stops_prev.iter().any(|&(stop, _)| stop != id)
    }

    /// Whether a Tab has left the draft of the field `id`, built or not at the time.
    pub(crate) fn tabbed_away(&self, id: Id) -> bool {
        self.tabbed_away.contains(&id)
    }

    /// Keep focus where it is (the focused field refuses to be left).
    pub(crate) fn refuse_tab(&mut self) {
        self.text_input.cancel();
    }

    /// The number of this frame.
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// Whether a modal or popup covers what is being built.
    pub(crate) fn keys_blocked(&self) -> bool {
        // A popup counts from the frame it is opened in, before it has been drawn; an
        // `open` flag that no popup answers to does not.
        let popup = !self.open.is_empty()
            && (!self.popups_prev.is_empty()
                || self
                    .open
                    .keys()
                    .any(|id| !self.open_before.contains_key(id)));
        self.layer != LAYER_POPUP && (self.modal.is_some() || self.modal_blocked_frame || popup)
    }

    /// Whether Tab gave `id` the focus this frame.
    pub(crate) fn tab_arrived(&self, id: Id) -> bool {
        self.tab_arrived == Some(id)
    }

    // ----- input accessors ------------------------------------------------------------

    /// Whether the OS window has keyboard focus. False before the first focus event.
    pub fn window_focused(&self) -> bool {
        self.window_focused
    }

    /// Pointer position in pixels.
    pub fn mouse(&self) -> Vec2 {
        self.mouse
    }

    /// Pointer motion this frame.
    pub fn mouse_delta(&self) -> Vec2 {
        self.mouse_delta
    }

    /// Whether `button` is held.
    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.down[button_index(button)]
    }

    /// Whether `button` went down this frame.
    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.pressed[button_index(button)]
    }

    /// Position where the current press began, retained through its release frame.
    pub fn mouse_press_origin(&self, button: MouseButton) -> Option<Vec2> {
        self.press_origin[button_index(button)]
    }

    /// Position where `button`'s current gesture began, through its release frame.
    /// With no current gesture, returns the current pointer position. Use
    /// [`Self::mouse_press_origin`] when the absence of a gesture matters.
    pub fn mouse_press_position(&self, button: MouseButton) -> Vec2 {
        self.mouse_press_origin(button).unwrap_or(self.mouse)
    }

    /// Whether `button` went up this frame.
    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.released[button_index(button)]
    }

    /// Wheel delta this frame (pixels; `y` is the vertical wheel).
    pub fn scroll_delta(&self) -> Vec2 {
        self.scroll
    }

    /// Keys pressed this frame.
    pub fn keys_pressed(&self) -> &[Key] {
        &self.keys
    }

    /// Whether `key` went down this frame.
    pub fn key_pressed(&self, key: Key) -> bool {
        self.keys.contains(&key)
    }

    /// Whether `key` is held.
    pub fn key_down(&self, key: Key) -> bool {
        self.keys_down.contains(&key)
    }

    /// Text typed this frame.
    pub fn typed(&self) -> &str {
        &self.typed
    }
}
