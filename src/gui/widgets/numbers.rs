use super::{
    Cursor, Id, NumberCommit, NumberReject, Range, Rect, Response, Sense, TextResponse, TextStyle,
    Ui, Vec2,
};

/// Number-field draft states; an untouched one is zero.
const EDITED: f32 = 1.0;
const HELD: f32 = 2.0;

impl Ui<'_> {
    // ----- numbers -----------------------------------------------------------------

    /// A horizontal slider over `range`. Fills the available width by default.
    pub fn slider(&mut self, value: &mut f32, range: Range) -> Response {
        self.slider_with_marker(value, range, None)
    }

    /// A slider with an optional measured-value marker (a tall thin line) on the track.
    pub fn slider_with_marker(
        &mut self,
        value: &mut f32,
        range: Range,
        marker: Option<f32>,
    ) -> Response {
        let style = self.style().clone();
        let natural = Vec2::new(self.available_width().max(40.0), style.row_height);
        let size = self.resolve_size(natural);
        let id = self.next_widget_id("slider");
        let r = self.allocate_response(size, Sense::DRAG, id);
        let enabled = self.enabled();
        let radius = 5.0;
        let track = Rect::from_min_size(
            Vec2::new(r.rect.min.x + radius, r.rect.center().y - 1.5),
            Vec2::new((r.rect.width() - radius * 2.0).max(1.0), 3.0),
        );
        if enabled && (r.dragged || r.pressed) {
            let f = ((self.gui().mouse().x - track.min.x) / track.width()).clamp(0.0, 1.0);
            *value = range.min + f * (range.max - range.min);
        }
        *value = range.clamp(*value);
        let frac = range.fraction(*value);
        let p = &style.palette;
        self.gui().paint_rect(track, p.line);
        let (filled, _) = track.split_left(track.width() * frac);
        self.gui()
            .paint_rect(filled, if enabled { p.accent } else { p.text_disabled });
        let knob = Vec2::new(track.min.x + track.width() * frac, track.center().y);
        self.gui().paint_circle(knob, radius, p.panel);
        self.gui().paint_circle(
            knob,
            radius - 1.0,
            if enabled { p.text } else { p.text_disabled },
        );
        if let Some(m) = marker {
            let x = track.min.x + track.width() * range.fraction(m);
            self.gui().paint_rect(
                Rect::new(x - 1.0, track.center().y - 8.5, 2.0, 17.0),
                if enabled { p.text } else { p.text_disabled },
            );
        }
        if (r.hovered || r.dragged) && enabled {
            self.gui().set_cursor(Cursor::EwResize);
        }
        r
    }

    /// A number that changes by dragging horizontally (`speed` units per pixel) and can
    /// be typed into after a double click. Shown with `decimals` digits.
    pub fn drag_value(
        &mut self,
        value: &mut f32,
        speed: f32,
        range: Range,
        decimals: usize,
    ) -> Response {
        self.drag_value_edit(value, speed, range, decimals).response
    }

    /// Drag a number, or double-click / Tab to it to type a new one over the selected
    /// text. Enter commits, Escape returns to the value, and by default so does losing
    /// focus; Tab moves on without committing. See [`Self::drag_value_edit_with`].
    ///
    /// Input never waits for a field. What is pressed while it is disabled, not drawn or
    /// in a background window is gone. An Enter or Tab from before such a spell commits
    /// nothing afterwards. A draft whose field is disabled for more than a second is
    /// dropped without a report. So is the draft of a field that commits on losing focus
    /// when it is not drawn for that long; a field without that gesture keeps its draft
    /// while hidden, and only a new Enter applies it.
    ///
    /// **A field that commits on losing focus, as this one does, can report `submitted`
    /// together with `blurred` without any confirming action of the user**: when the
    /// application opens a modal or calls `set_focus(None)`, or when the draft is left
    /// after an interruption. Where that matters, as for a target angle, use a field
    /// that only Enter commits ([`NumberCommit`] with both off), or treat a `blurred`
    /// report as not confirmed.
    pub fn drag_value_edit(
        &mut self,
        value: &mut f32,
        speed: f32,
        range: Range,
        decimals: usize,
    ) -> TextResponse {
        self.drag_value_edit_with(value, speed, range, decimals, NumberCommit::default())
    }

    /// [`Self::drag_value_edit`] with a choice of committing gestures. A draft that is
    /// not a finite number is reported in `rejected` and Tab does not leave it. A field
    /// nobody typed into never rewrites `value`. Committed numbers are clamped to `range`.
    pub fn drag_value_edit_with(
        &mut self,
        value: &mut f32,
        speed: f32,
        range: Range,
        decimals: usize,
        commit: NumberCommit,
    ) -> TextResponse {
        let style = self.style().clone();
        let id = self.next_widget_id("drag");
        let edit_id = id.with("edit");
        let state_id = id.with("state");
        let before = *value;
        let size = self.resolve_size(Vec2::new(80.0, style.control_height));
        // A host may disable its fields for a moment while it applies an edit. A field
        // that just took input keeps its draft meanwhile.
        let enabled = self.enabled();
        let (was_enabled, was_drawn, missed) = self.gui().field_drawn(edit_id, enabled);
        let usable = self.gui().field_usable(edit_id, enabled);
        let blocked = self.gui().keys_blocked();
        let interrupted = !enabled || missed || blocked || self.gui().window_lost();
        // Disabled too long, or away so long that leaving it would now commit: what
        // was typed must never be applied later. A draft that only Enter commits may
        // be left and come back to.
        let stale = if enabled {
            !was_drawn && commit.on_blur
        } else {
            !was_enabled
        };
        // The focus stays: it is the place the next Tab goes on from.
        if stale {
            self.gui().set_string(edit_id, None);
        }
        if usable && self.gui().tab_arrived(edit_id) && self.gui().string(edit_id).is_none() {
            self.begin_number_edit(edit_id, state_id, *value, decimals);
        }
        if let Some(mut buf) = self.gui().string(edit_id).cloned() {
            // A field being typed into is not being dragged.
            if self.gui().is_active(id) {
                self.gui().clear_active();
            }
            let t = self.text_field(edit_id, &mut buf, size, "", false);
            let focused = self.gui().has_focus(edit_id);
            let state = self.gui().scalar(state_id);
            // Typing the shown text again changes nothing on screen but is still an entry.
            let retyped = self.enabled() && !blocked && self.gui().entering_text(edit_id);
            let edited = t.changed || retyped || state >= EDITED;
            // What an interruption went through is left for a new Enter to apply, unless
            // leaving the field commits anyway: then it is handed over as any blur, so
            // that a host waiting for the draft to end is told, and told once.
            // Nor may a Tab turn into a commit where it is not one, whatever kept the
            // field from seeing it: a modal opened with it, or one of the above.
            let tabbed = !commit.on_tab
                && edited
                && (self.gui().tabbed_away(edit_id)
                    || !focused && self.gui().key_pressed(crate::Key::Tab));
            let mut held = state >= HELD || tabbed || edited && interrupted && !commit.on_blur;
            let parsed = match buf.trim().parse::<f32>() {
                Ok(v) if v.is_finite() => Ok(v),
                Ok(_) => Err(NumberReject::NotFinite),
                Err(_) => Err(NumberReject::NotANumber),
            };
            // `Some(apply)` ends the edit.
            let mut close = None;
            let mut submitted = false;
            let mut rejected = None;
            let mut blurred = false;
            let paused = !self.enabled();
            if self.gui().escapes(edit_id) {
                // This Escape is spent here, even on a field that takes nothing else.
                if focused {
                    self.gui().use_keyboard();
                }
                close = Some(false);
            } else if paused {
                // `text_field` took nothing in, and nothing is kept for later.
            } else if t.submitted {
                match parsed {
                    Ok(_) => {
                        submitted = true;
                        close = Some(edited);
                    }
                    Err(reason) => rejected = Some(reason),
                }
            } else if self.gui().tab_leaving(edit_id) {
                if !edited {
                    close = Some(false);
                } else if let Err(reason) = parsed {
                    rejected = Some(reason);
                    self.gui().refuse_tab();
                } else if commit.on_tab && !held && !interrupted {
                    submitted = true;
                    close = Some(true);
                } else if !commit.on_tab || held {
                    held = true;
                }
            } else if !focused {
                if !edited {
                    close = Some(false);
                } else if !held && commit.on_blur {
                    submitted = parsed.is_ok();
                    rejected = parsed.err();
                    blurred = true;
                    close = Some(submitted);
                } else {
                    held = true;
                }
            }
            if let Some(apply) = close {
                if let (true, Ok(v)) = (apply, parsed) {
                    *value = range.clamp(v);
                }
                self.gui().set_string(edit_id, None);
                // Tab still needs to know where it starts from.
                if self.gui().has_focus(edit_id) && !self.gui().tab_leaving(edit_id) {
                    self.gui().move_focus(None);
                }
            } else {
                self.gui().set_string(edit_id, Some(buf));
                let state = if held {
                    HELD
                } else if edited {
                    EDITED
                } else {
                    0.0
                };
                self.gui().set_scalar(state_id, state);
                if held {
                    self.mark_unapplied(&t.response);
                }
            }
            return TextResponse {
                response: t.response,
                changed: value.to_bits() != before.to_bits(),
                submitted,
                rejected,
                blurred,
            };
        }
        // A drag does not go on through a spell in which the field could not be used. The
        // old capture goes before this frame's input is read, so that it moves nothing,
        // while a press made now takes a new one.
        if (!enabled || missed || blocked) && self.gui().is_active(id) {
            self.gui().clear_active();
        }
        self.gui().idle_focus(edit_id);
        let r = self.allocate_response(size, Sense::DRAG, id);
        let enabled = self.enabled();
        if usable {
            self.gui().tab_stop(edit_id, r.rect, enabled);
        }
        if r.pressed {
            self.gui().set_scalar(id.with("start_value"), *value);
        }
        // With only Enter committing, a drag fills the draft instead of the value.
        let enter_only = !commit.on_tab && !commit.on_blur;
        let mut preview = None;
        if enabled && (r.dragged || r.drag_released) {
            if let Some(origin) = self.gui().mouse_press_origin(crate::MouseButton::Left) {
                let start = self.gui().scalar(id.with("start_value"));
                let dragged = range.clamp(start + (self.gui().mouse().x - origin.x) * speed);
                if enter_only {
                    preview = Some(dragged);
                } else {
                    *value = dragged;
                }
            }
        }
        let text = format!("{:.decimals$}", preview.unwrap_or(*value));
        if r.drag_released && text != format!("{value:.decimals$}") {
            if let Some(dragged) = preview {
                self.begin_number_edit(edit_id, state_id, dragged, decimals);
                self.gui().set_scalar(state_id, HELD);
                self.gui().claim_focus(edit_id);
            }
        }
        let measured = self
            .gui()
            .measure_styled(&text, style.font_size, TextStyle::MONO);
        if enabled && r.double_clicked {
            self.begin_number_edit(edit_id, state_id, *value, decimals);
            self.gui().claim_focus(edit_id);
            self.gui().clear_active();
        }
        let p = &style.palette;
        let (bg, fg, border) = if !enabled {
            (p.background, p.text_disabled, p.line_hard)
        } else if r.hovered || r.dragged {
            (p.sunken, p.text, p.text_faint)
        } else {
            (p.sunken, p.text, p.line_hard)
        };
        self.gui()
            .paint_rounded_rect(r.rect, style.radius.field, bg);
        self.gui()
            .paint_rounded_rect_outline(r.rect, style.radius.field, 1.0, border);
        let pos = Vec2::new(r.rect.min.x + 5.0, r.rect.center().y - measured.y * 0.5);
        self.gui().push_clip(r.rect.shrink2(Vec2::new(5.0, 0.0)));
        self.gui()
            .paint_text_styled(&text, pos, style.font_size, fg, TextStyle::MONO);
        self.gui().pop_clip();
        if (r.hovered || r.dragged) && enabled {
            self.gui().set_cursor(Cursor::EwResize);
        }
        TextResponse {
            response: r,
            changed: value.to_bits() != before.to_bits(),
            submitted: false,
            rejected: None,
            blurred: false,
        }
    }

    /// A held draft is not the value: a heavier outline and a `!`, so that it does not
    /// rest on colour alone.
    pub fn mark_unapplied(&mut self, field: &Response) {
        let style = self.style().clone();
        let danger = style.palette.danger;
        let rect = field.rect;
        let gui = self.gui();
        gui.paint_rounded_rect_outline(rect, style.radius.field, 2.0, danger);
        let size = gui.measure_styled("!", style.font_size, TextStyle::SEMIBOLD);
        let at = Vec2::new(rect.max.x - size.x - 5.0, rect.center().y - size.y * 0.5);
        gui.push_clip(rect);
        gui.paint_text_styled("!", at, style.font_size, danger, TextStyle::SEMIBOLD);
        gui.pop_clip();
        gui.tooltip(field.id, "Not applied: Enter applies, Escape discards");
    }

    /// Start typing into a number field, with the whole value selected.
    fn begin_number_edit(&mut self, edit_id: Id, state_id: Id, value: f32, decimals: usize) {
        let text = format!("{value:.decimals$}");
        let gui = self.gui();
        gui.select_all_text(edit_id, text.chars().count());
        gui.set_scalar(state_id, 0.0);
        gui.set_string(edit_id, Some(text));
    }

    /// A progress bar (`0..=1`): a sunken groove with an accent fill.
    pub fn progress(&mut self, fraction: f32) -> Response {
        let style = self.style().clone();
        let natural = Vec2::new(self.available_width().max(20.0), 5.0);
        let size = self.resolve_size(natural);
        let id = self.next_widget_id("progress");
        let r = self.allocate_response(size, Sense::HOVER, id);
        self.gui().paint_rect(r.rect, style.palette.sunken);
        let (filled, _) = r.rect.split_left(r.rect.width() * fraction.clamp(0.0, 1.0));
        self.gui().paint_rect(filled, style.palette.accent);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn range_fraction() {
        let r = Range::new(-1.0, 1.0);
        assert!((r.fraction(0.0) - 0.5).abs() < 1e-6);
        assert_eq!(Range::new(2.0, 2.0).fraction(5.0), 0.0);
    }
}
