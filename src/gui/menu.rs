//! Menu bar with drop-down menus, and context menus.

use glam::Vec2;

use crate::window::event::Cursor;

use super::builder::Ui;
use super::frame::LAYER_POPUP;
use super::types::{Dir, Id, Rect, Sense};

/// Minimum drop-down width.
const POPUP_MIN_WIDTH: f32 = 190.0;
/// Drop-down inner padding.
const POPUP_PAD: f32 = 2.0;

/// One open drop-down.
#[derive(Debug)]
pub struct Menu<'a, 'g> {
    ui: &'a mut Ui<'g>,
    id: Id,
    width: f32,
    /// Widest content built so far; sizes the popup on the next frame.
    natural: f32,
}

impl Menu<'_, '_> {
    /// A noninteractive group heading, clipped to the menu width.
    /// It does not change the menu's enabled state or close the popup.
    pub fn heading(&mut self, text: &str) {
        self.ui.set_next_width(self.width);
        let _ = self.ui.heading(text);
    }

    /// Enable or disable rows built after this call. Disabled rows cannot be activated.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.ui.set_enabled(enabled);
    }

    /// A menu item. Returns `true` when clicked (the menu closes).
    pub fn item(&mut self, text: &str) -> bool {
        self.item_shortcut(text, "")
    }

    /// A menu item with a right-aligned hint (a shortcut key).
    pub fn item_shortcut(&mut self, text: &str, hint: &str) -> bool {
        self.natural = self.natural.max(self.ui.menu_row_width(text, hint));
        self.ui.set_next_width(self.width);
        let r = self.ui.menu_row(text, false, hint);
        if r.clicked {
            self.ui.gui().close_popups();
            return true;
        }
        false
    }

    /// A checkable item; `checked` is toggled on click. Returns `true` when toggled. The
    /// menu stays open (toggles are usually flipped several at a time).
    pub fn toggle(&mut self, text: &str, checked: &mut bool) -> bool {
        self.natural = self.natural.max(self.ui.menu_row_width(text, ""));
        self.ui.set_next_width(self.width);
        let r = self.ui.menu_row(text, *checked, "");
        if r.clicked {
            *checked = !*checked;
            return true;
        }
        false
    }

    /// The next row's identity, for rows whose labels may repeat.
    pub(super) fn set_next_id(&mut self, source: impl core::hash::Hash) {
        self.ui.set_next_id(source);
    }

    /// One row of a single choice; picking it closes the menu.
    pub(super) fn choice(&mut self, text: &str, selected: bool) -> bool {
        self.natural = self.natural.max(self.ui.menu_row_width(text, ""));
        self.ui.set_next_width(self.width);
        let r = self.ui.menu_row(text, selected, "");
        if r.clicked {
            self.ui.gui().close_popups();
        }
        r.clicked
    }

    /// A group separator: a rule with a little air on both sides.
    pub fn separator(&mut self) {
        let line = self.ui.style().palette.line;
        self.ui.add_space(3.0);
        let rect = self.ui.allocate(Vec2::new(self.width, 1.0));
        self.ui.gui().paint_rect(rect, line);
        self.ui.add_space(3.0);
    }

    /// The id of this menu.
    pub fn id(&self) -> Id {
        self.id
    }
}

impl Ui<'_> {
    /// A horizontal menu bar. Call [`Ui::menu`] inside `add` for each drop-down.
    pub fn menu_bar(&mut self, add: impl FnOnce(&mut Ui<'_>)) {
        let style = self.style().clone();
        let row = self.allocate_row(style.menu_height);
        self.gui().paint_rect(row, style.palette.header);
        let id = self.make_id("menu_bar");
        let mut bar = self.child(id, row.shrink2(Vec2::new(4.0, 0.0)), Dir::Horizontal);
        bar.set_gap(0.0);
        bar.set_align(super::types::Align::Center);
        add(&mut bar);
    }

    /// A drop-down `title` in a menu bar (or a stand-alone menu button). While another
    /// menu of the same bar is open, hovering this one switches to it.
    pub fn menu(&mut self, title: &str, add: impl FnOnce(&mut Menu<'_, '_>)) {
        let style = self.style().clone();
        let p = style.palette;
        let radius = style.radius.control;
        let popup_radius = style.radius.popup;
        let id = self.make_id(("menu", title));
        let bar_id = self.id();
        let m = self.gui().measure(title, style.font_size);
        let size = self.resolve_size(Vec2::new(m.x + 16.0, style.row_height));
        let r = self.allocate_response(size, Sense::CLICK, id.with("title"));
        let open_before = self.gui().is_open(id);
        if r.clicked {
            let was = self.gui().was_open(id);
            self.gui().close_popups();
            self.gui().set_open(id, !was);
        } else if r.hovered
            && !open_before
            && self.gui().any_popup_open()
            && self.sibling_open(bar_id)
        {
            self.gui().close_popups();
            self.gui().set_open(id, true);
        }
        let open = self.gui().is_open(id);
        // Title: transparent; hover = raised + border; open = accent tint + accent border.
        if open {
            self.gui().paint_rounded_rect(r.rect, radius, p.accent_bg);
            self.gui()
                .paint_rounded_rect_outline(r.rect, radius, 1.0, p.accent);
        } else if r.hovered {
            self.gui().paint_rounded_rect(r.rect, radius, p.raised);
            self.gui()
                .paint_rounded_rect_outline(r.rect, radius, 1.0, p.line);
        }
        if r.hovered {
            self.gui().set_cursor(Cursor::Pointer);
        }
        let pos = r.rect.min + (r.rect.size() - m) * 0.5;
        self.gui().paint_text(title, pos, style.font_size, p.text);

        if open {
            // Remember which bar owns the open menu so siblings can take over on hover.
            self.gui().set_scalar(bar_id.with("open_menu"), 1.0);
            let anchor = r.rect;
            let (width, x) = self.popup_span(id, anchor.min.x);
            let max_h = self.gui().size().y - anchor.max.y - 8.0;
            let rect = Rect::from_min_size(
                Vec2::new(x, anchor.max.y),
                Vec2::new(width, max_h.max(style.row_height)),
            );
            let prev = self.gui().layer();
            self.gui().set_layer(LAYER_POPUP);
            let paint = self.gui().begin_menu_popup_paint();
            let shadow = [
                self.gui().reserve_rect(),
                self.gui().reserve_rect(),
                self.gui().reserve_rect(),
            ];
            let border = self.gui().reserve_rect();
            let handle = self.gui().reserve_rect();
            let used = {
                let mut c = self.child(
                    id.with("popup"),
                    rect.shrink(1.0 + POPUP_PAD),
                    Dir::Vertical,
                );
                c.set_gap(0.0);
                let mut menu = Menu {
                    ui: &mut c,
                    id,
                    width: width - 2.0 - POPUP_PAD * 2.0,
                    natural: 0.0,
                };
                add(&mut menu);
                let natural = menu.natural;
                c.gui().set_scalar(id.with("menu_natural"), natural);
                c.used_size()
            };
            let outer =
                Rect::from_min_size(rect.min, Vec2::new(width, used.y + 2.0 + POPUP_PAD * 2.0));
            for (i, h) in shadow.into_iter().enumerate() {
                let t = (i + 1) as f32 / 3.0;
                let spread = 12.0 * (1.0 - t);
                self.gui().fill_reserved_rounded(
                    h,
                    outer.translate(Vec2::new(0.0, 6.0)).expand(spread),
                    popup_radius + spread,
                    [0.0, 0.0, 0.0, 0.12 * t],
                );
            }
            self.gui().fill_reserved_rounded(
                border,
                outer.expand(1.0),
                popup_radius + 1.0,
                p.line_hard,
            );
            self.gui()
                .fill_reserved_rounded(handle, outer, popup_radius, p.popup);
            self.gui().register_popup(outer.expand(1.0));
            if let Some(paint) = paint {
                self.gui().finish_anchored_popup_paint(paint);
            }
            self.gui().set_layer(prev);
        } else {
            self.gui().set_scalar(bar_id.with("open_menu"), 0.0);
        }
    }

    /// Whether a sibling menu of `bar_id` was open on the previous frame.
    fn sibling_open(&mut self, bar_id: Id) -> bool {
        self.gui().scalar(bar_id.with("open_menu")) > 0.0
    }

    /// A context menu opened by a right click on `response`'s widget.
    pub fn context_menu(
        &mut self,
        response: &super::types::Response,
        add: impl FnOnce(&mut Menu<'_, '_>),
    ) {
        let id = response.id.with("context");
        if response.secondary_clicked {
            self.gui().close_popups();
            self.gui().set_open(id, true);
            let at = self.gui().mouse();
            self.gui().set_vec2(id, Some(at));
        }
        let at = self.gui().vec2(id).unwrap_or(response.rect.min);
        self.popup_menu(id, at, add);
    }

    /// Width and left edge of the popup `id` anchored at `x`: wide enough for last
    /// frame's content, and inside the window.
    fn popup_span(&mut self, id: Id, x: f32) -> (f32, f32) {
        let natural = self.gui().scalar(id.with("menu_natural"));
        let screen = self.gui().size().x;
        let width = (natural + 2.0 + POPUP_PAD * 2.0)
            .max(POPUP_MIN_WIDTH)
            .min((screen - 2.0).max(1.0));
        (width, x.min(screen - width - 1.0).max(1.0))
    }

    /// The menu `id` with its top left corner at `at`, while it is open.
    pub(super) fn popup_menu(&mut self, id: Id, at: Vec2, add: impl FnOnce(&mut Menu<'_, '_>)) {
        if !self.gui().is_open(id) {
            return;
        }
        let style = self.style().clone();
        let (width, x) = self.popup_span(id, at.x);
        // Keep the whole menu on screen, using the height it had last frame.
        let screen_h = self.gui().size().y;
        let height = self.gui().scalar(id.with("menu_height"));
        let at = Vec2::new(x, at.y.min(screen_h - height - 1.0).max(0.0));
        let prev = self.gui().layer();
        self.gui().set_layer(LAYER_POPUP);
        let paint = self.gui().begin_window_popup_paint();
        let border = self.gui().reserve_rect();
        let handle = self.gui().reserve_rect();
        let rect = Rect::from_min_size(at, Vec2::new(width, self.gui().size().y - at.y));
        let used = {
            let mut c = self.child(
                id.with("popup"),
                rect.shrink(1.0 + POPUP_PAD),
                Dir::Vertical,
            );
            c.set_gap(0.0);
            let mut menu = Menu {
                ui: &mut c,
                id,
                width: width - 2.0 - POPUP_PAD * 2.0,
                natural: 0.0,
            };
            add(&mut menu);
            let natural = menu.natural;
            c.gui().set_scalar(id.with("menu_natural"), natural);
            c.used_size()
        };
        let outer = Rect::from_min_size(at, Vec2::new(width, used.y + 2.0 + POPUP_PAD * 2.0));
        self.gui()
            .set_scalar(id.with("menu_height"), outer.height());
        self.gui()
            .fill_reserved(border, outer.expand(1.0), style.palette.line_hard);
        self.gui().fill_reserved(handle, outer, style.palette.popup);
        self.gui().register_popup(outer.expand(1.0));
        if let Some(paint) = paint {
            self.gui().finish_anchored_popup_paint(paint);
        }
        self.gui().set_layer(prev);
    }
}
