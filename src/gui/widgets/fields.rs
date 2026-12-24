use super::{Cursor, Id, Key, Rect, Sense, TextResponse, TextStyle, Ui, Vec2};

impl Ui<'_> {
    // ----- text input --------------------------------------------------------------

    /// A single-line text field over the available width.
    pub fn text_input(&mut self, text: &mut String) -> TextResponse {
        self.text_input_hint(text, "")
    }

    /// A text field with a placeholder shown while empty.
    pub fn text_input_hint(&mut self, text: &mut String, hint: &str) -> TextResponse {
        let h = self.style().control_height;
        let natural = Vec2::new(self.available_width().max(40.0), h);
        let size = self.resolve_size(natural);
        let id = self.next_widget_id("text");
        self.text_field(id, text, size, hint, true)
    }

    /// A text field with an explicit id and size.
    pub fn text_input_sized(&mut self, id: Id, text: &mut String, size: Vec2) -> TextResponse {
        self.text_field(id, text, size, "", true)
    }

    pub(super) fn text_field(
        &mut self,
        id: Id,
        text: &mut String,
        size: Vec2,
        hint: &str,
        ime: bool,
    ) -> TextResponse {
        let style = self.style().clone();
        let ts = TextStyle::MONO;
        let r = self.allocate_response(size, Sense::DRAG, id);
        let mut chars: Vec<char> = text.chars().collect();
        let pad = 5.0;
        let inner = r.rect.shrink2(Vec2::new(pad, 0.0));
        // How far the focused field has scrolled to keep its caret in view.
        let scroll_id = id.with("scroll-x");
        let text_x = inner.min.x - self.gui().scalar(scroll_id);
        let enabled = self.enabled();
        // Under a modal or popup a field takes nothing from the keyboard.
        let takes_keys = enabled && !self.gui().keys_blocked();
        if self.gui().field_usable(id, enabled) {
            self.gui().tab_stop(id, r.rect, enabled);
            if self.gui().tab_arrived(id) {
                self.gui().select_all_text(id, chars.len());
            }
        }
        let mut edit = self.gui().text_edit(id, chars.len());
        if !enabled {
            self.gui().idle_focus(id);
        }
        // Keys typed before a click that took the focus away are still this field's,
        // and go in before the pointer moves the caret.
        let early = Some(self.gui().keys_before_click(id)).filter(|k| takes_keys && !k.is_empty());
        let left = early.is_some();
        let (typed, entered) = self.gui().edit_text(id, text, &mut edit, early);
        if left {
            chars = text.chars().collect();
        }

        if enabled && (r.pressed || r.dragged || r.drag_released) {
            self.gui().move_focus(Some(id));
            let origin = self.gui().mouse_press_position(crate::MouseButton::Left).x;
            let mouse = self.gui().mouse().x;
            for (mx, extend) in [(origin, self.gui().key_down(Key::Shift)), (mouse, true)]
                .into_iter()
                .skip(usize::from(!r.pressed))
            {
                let mut best = chars.len();
                let mut best_d = f32::INFINITY;
                for i in 0..=chars.len() {
                    let prefix: String = chars[..i].iter().collect();
                    let w = self.gui().measure_styled(&prefix, style.font_size, ts).x;
                    let d = (text_x + w - mx).abs();
                    if d < best_d {
                        best_d = d;
                        best = i;
                    }
                }
                edit.move_to(best, extend);
            }
        }
        let focused = self.gui().has_focus(id) && takes_keys;
        if focused || left {
            self.gui().use_keyboard();
        }
        let keys = focused.then(|| self.gui().keys_after_click(id));
        let (changed, submitted) = self.gui().edit_text(id, text, &mut edit, keys);
        let (changed, submitted) = (changed || typed, submitted || entered);
        if focused && self.gui().key_pressed(Key::Escape) {
            self.gui().move_focus(None);
        }
        let chars: Vec<char> = text.chars().collect();

        let p = &style.palette;
        let (bg, border) = if !enabled {
            (p.background, p.line_hard)
        } else if focused {
            (p.sunken, p.accent)
        } else if r.hovered {
            (p.sunken, p.text_faint)
        } else {
            (p.sunken, p.line_hard)
        };
        self.gui()
            .paint_rounded_rect(r.rect, style.radius.field, bg);
        self.gui()
            .paint_rounded_rect_outline(r.rect, style.radius.field, 1.0, border);
        // What is shown: the value, or while composing the value with the unfinished
        // text in place of the selection.
        let composition = self.gui().composition(id).filter(|_| focused && ime);
        let selection = edit.selection();
        let mut shown = chars;
        // The caret, and for a composition the range of the preedit and of the IME's
        // clause in `shown`.
        let (caret, marked) = match &composition {
            Some((preedit, cursor)) => {
                // Byte offsets from the IME; one inside a character rounds up.
                let at = |byte: usize| {
                    selection.start + preedit.char_indices().take_while(|c| c.0 < byte).count()
                };
                let end = selection.start + preedit.chars().count();
                drop(shown.splice(selection.clone(), preedit.chars()));
                let clause = cursor.map_or(0..0, |(from, to)| at(from.min(to))..at(from.max(to)));
                (
                    cursor.map(|(_, to)| at(to)),
                    Some((selection.start..end, clause)),
                )
            }
            None => (Some(edit.cursor), None),
        };
        let shown_text: String = shown.iter().collect();
        let offset = |ui: &mut Self, index: usize| {
            let prefix: String = shown[..index].iter().collect();
            ui.gui().measure_styled(&prefix, style.font_size, ts).x
        };
        // With a hidden IME cursor the candidates still belong after the preedit.
        let follow = caret.unwrap_or_else(|| marked.as_ref().map_or(0, |m| m.0.end));
        let caret_offset = offset(self, follow);
        let scroll = if focused {
            let view = inner.width();
            let full = offset(self, shown.len());
            // The whole preedit if it fits, and the caret in any case.
            let end = marked
                .as_ref()
                .map_or(caret_offset, |(preedit, _)| offset(self, preedit.end));
            self.gui()
                .scalar(scroll_id)
                .max(caret_offset.max(end) + 1.0 - view)
                .min(caret_offset)
                .min((full + 1.0 - view).max(0.0))
                .max(0.0)
        } else {
            0.0
        };
        self.gui().set_scalar(scroll_id, scroll);
        let text_x = inner.min.x - scroll;
        let measured = self.gui().measure_styled(&shown_text, style.font_size, ts);
        let y = r.rect.center().y - measured.y.max(style.font_size * 1.2) * 0.5;
        let line = style.font_size * 1.2;
        let fg = if enabled { p.text } else { p.text_disabled };
        self.gui().push_clip(inner);
        // The part of `shown` in `range`, as a horizontal span on screen.
        let span = |ui: &mut Self, range: core::ops::Range<usize>| {
            let start = offset(ui, range.start);
            (text_x + start, offset(ui, range.end) - start)
        };
        let highlighted = match &marked {
            Some((_, clause)) => clause.clone(),
            None => selection,
        };
        if focused && !highlighted.is_empty() {
            let (x, width) = span(self, highlighted);
            self.gui()
                .paint_rect(Rect::new(x, y, width, line), p.accent_bg);
        }
        if shown.is_empty() && !hint.is_empty() && !focused {
            self.gui()
                .paint_text(hint, Vec2::new(text_x, y), style.font_size, p.text_faint);
        } else {
            self.gui().paint_text_styled(
                &shown_text,
                Vec2::new(text_x, y),
                style.font_size,
                fg,
                ts,
            );
        }
        if let Some((preedit, clause)) = marked {
            let (x, width) = span(self, preedit);
            self.gui()
                .paint_rect(Rect::new(x, y + line - 1.0, width, 1.0), p.text);
            if !clause.is_empty() {
                let (x, width) = span(self, clause);
                self.gui()
                    .paint_rect(Rect::new(x, y + line - 2.0, width, 2.0), p.text);
            }
        }
        let cx = text_x + caret_offset;
        if caret.is_some() && focused && (self.gui().time() * 2.0).fract() < 0.5 {
            self.gui()
                .paint_rect(Rect::new(cx, y + 1.0, 1.0, line - 2.0), p.text);
        }
        // A field that just gave up focus takes no IME. Whether the caret is on screen
        // is decided by the GUI once any scroll correction has moved it.
        if ime && self.gui().has_focus(id) && enabled {
            self.gui().request_ime(id, Rect::new(cx, y, 1.0, line));
        }
        self.gui().pop_clip();
        if r.hovered && enabled {
            self.gui().set_cursor(Cursor::Text);
        }
        TextResponse {
            response: r,
            changed,
            submitted,
            rejected: None,
            blurred: false,
        }
    }
}
