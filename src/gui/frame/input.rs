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
        self.text_input.update(events);
        self.size = Vec2::new(width.max(1) as f32, height.max(1) as f32);
        self.dt = dt;
        self.time += dt;
        self.frame += 1;
        self.pressed = [false; 3];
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

        if let Some(id) = self.focus_next.take() {
            self.focus = Some(id);
            self.arrived = Some(id);
        }
        if self.pressed[0] {
            // A press anywhere defocuses; the field under the pointer re-claims focus.
            self.focus = None;
        }
        self.move_tab_focus();
        // A capture ends on the release frame *after* widgets have seen it (so a click can
        // complete); anything still active with the button up is stale.
        if !self.down[0] && !self.released[0] {
            self.active = None;
        }
        self.hover = None;
        self.wants_pointer = self.active.is_some();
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

    /// Apply last frame's Tab to the fields it built, then take this frame's.
    fn move_tab_focus(&mut self) {
        core::mem::swap(&mut self.tab_stops, &mut self.tab_stops_prev);
        self.tab_stops.clear();
        self.tab_arrived = None;
        let pending = self.tab_pending.take();
        // A click in the same frame wins over the keyboard.
        if let Some(backward) = pending.filter(|_| !self.pressed[0]) {
            let stops = &self.tab_stops_prev;
            let len = stops.len();
            let at = self
                .focus
                .and_then(|id| stops.iter().position(|stop| *stop == id));
            let next = match at {
                _ if len == 0 => None,
                Some(i) if backward => Some(stops[(i + len - 1) % len]),
                Some(i) => Some(stops[(i + 1) % len]),
                None if backward => Some(stops[len - 1]),
                None => Some(stops[0]),
            };
            if let Some(next) = next.filter(|next| self.focus != Some(*next)) {
                self.focus = Some(next);
                self.tab_arrived = Some(next);
                self.arrived = Some(next);
            }
        }
        self.tab_pending = self.text_input.tab();
    }

    /// Before this frame's input: drop what was waiting for a window or a field that
    /// has since gone away. Judged against the frame just built.
    fn expire_pending_input(&mut self, events: &[Event]) {
        let mut lost = false;
        for event in events {
            if let Event::Focused { focused } = event {
                lost |= !focused;
                self.window_away = !focused;
            }
        }
        lost |= self.window_away;
        let frame = self.frame;
        let gone = |id: &Id| {
            self.fields_live
                .get(id)
                .is_some_and(|&built| built != frame)
        };
        if self.arrived.is_some() && self.arrived == self.focus {
            if self.focus.as_ref().is_some_and(gone) {
                self.focus = None;
                self.text_input.drop_waiting();
            }
        } else if self.focus.as_ref().is_some_and(gone) {
            self.text_input.drop_waiting();
        }
        self.arrived = None;
        if lost {
            self.focus_next = None;
            self.tab_pending = None;
            self.text_input.drop_waiting();
        }
    }

    /// An input field is being built. A disabled one takes nothing that was on its
    /// way to it: neither the focus just moved there nor the input behind it.
    pub(crate) fn field_built(&mut self, id: Id, enabled: bool) {
        if enabled {
            let _ = self.fields_live.insert(id, self.frame);
            return;
        }
        let _ = self.fields_live.entry(id).or_insert(0);
        if self.focus == Some(id) && self.arrived == Some(id) {
            self.focus = None;
            self.arrived = None;
            self.tab_pending = None;
            self.text_input.drop_waiting();
        }
    }

    /// Whether the window is in the background, for any part of this frame.
    pub(crate) fn window_away(&self) -> bool {
        self.window_away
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
    pub(crate) fn entering_text(&self) -> bool {
        self.text_input.has_text()
    }

    /// Whether Tab gave the field `id` the focus this frame (`id` as the field itself
    /// reports it: the edit id of a number field).
    pub fn number_field_opened_by_tab(&self, id: Id) -> bool {
        self.tab_arrived(id.with("edit"))
    }

    /// Offer an input field to Tab navigation. Hidden fields and fields behind a popup
    /// or modal are left out.
    pub(crate) fn tab_stop(&mut self, id: Id, rect: Rect) {
        let open = self.layer == LAYER_POPUP
            || (self.modal.is_none() && !self.modal_blocked_frame && self.popups_prev.is_empty());
        if open && self.clip_rect().contains(rect.center()) {
            self.tab_stops.push(id);
        }
    }

    /// Whether Tab is about to take focus from the field `id` to another one.
    pub(crate) fn tab_leaving(&self, id: Id) -> bool {
        self.focus == Some(id)
            && self.tab_pending.is_some()
            && self.tab_stops_prev.iter().any(|stop| *stop != id)
    }

    /// Keep focus where it is (the focused field refuses to be left).
    pub(crate) fn refuse_tab(&mut self) {
        self.tab_pending = None;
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
