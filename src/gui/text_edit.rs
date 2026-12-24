//! Single-line widget editing and clipboard input.

use std::{collections::VecDeque, ops::Range};

use super::Id;
use crate::window::event::{Event, ImeEvent, Key, MouseButton};

#[derive(Clone, Copy)]
pub(crate) struct TextEdit {
    pub cursor: usize,
    pub anchor: usize,
}

impl TextEdit {
    pub(super) fn selection(self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub(super) fn move_to(&mut self, cursor: usize, extend: bool) {
        self.cursor = cursor;
        if !extend {
            self.anchor = cursor;
        }
    }
}

#[derive(Default)]
pub(super) struct TextInput {
    /// This frame's input for the focused field.
    events: Vec<Event>,
    /// The field `events` belong to: the one a Tab named, or the one that had the focus
    /// as the frame began. `None`: whoever has the focus takes them.
    target: Option<Id>,
    /// Where in `events` the mouse button went down. What is before it is `target`'s;
    /// what is after it belongs to whichever field the click gave the focus.
    click: Option<usize>,
    /// The Tabs of this frame, `true` for Shift+Tab, each with what was typed after it.
    /// Where they go is known once the frame's fields are.
    tabs: Vec<(bool, Vec<Event>)>,
    /// Fields still to be visited, each with what was typed for it: one a frame.
    queue: VecDeque<(Id, Vec<Event>)>,
    // Keep ownership alive so other Linux applications can request copied text.
    clipboard: Option<arboard::Clipboard>,
}

impl TextInput {
    /// Take in a frame's events. What comes before its first Tab follows what is
    /// already queued.
    pub(super) fn update(&mut self, events: &[Event]) {
        // A click overrides the Tabs not yet acted on, and so what was typed behind them.
        let overridden = self.click_overrides(events);
        self.events.clear();
        self.target = None;
        self.click = None;
        for event in events {
            match event {
                // What is on its way to another field does not wait out a spell without
                // the window.
                Event::Focused { focused: false } => {
                    if !self.queue.is_empty() {
                        self.events.clear();
                    }
                    self.drop_waiting();
                }
                // What was typed behind a Tab, or between two clicks, goes nowhere.
                Event::MousePress {
                    button: MouseButton::Left,
                    ..
                } => {
                    self.tabs.clear();
                    self.events.truncate(self.click.unwrap_or(usize::MAX));
                    self.click = Some(self.events.len());
                }
                Event::KeyPress { .. } | Event::Text { .. } | Event::Ime(ImeEvent::Commit(_)) => {
                    if let Some(backward) = tab_direction(event) {
                        self.tabs.push((backward, Vec::new()));
                        continue;
                    }
                    let values = match self.tabs.last_mut() {
                        Some((_, values)) => values,
                        None => &mut self.events,
                    };
                    values.push(event.clone());
                }
                _ => {}
            }
        }
        if let Some((_, values)) = self.queue.back_mut() {
            values.append(&mut self.events);
        }
        if overridden {
            self.drop_before_click();
        }
    }

    /// Give what was typed before this frame's click to no field.
    pub(super) fn drop_before_click(&mut self) {
        if let Some(at) = self.click {
            self.events.drain(..at).for_each(drop);
            self.click = Some(0);
        }
    }

    /// Whether these events click away from a Tab of an earlier frame.
    fn click_overrides(&mut self, events: &[Event]) -> bool {
        let clicked = events.iter().any(|event| {
            matches!(
                event,
                Event::MousePress {
                    button: MouseButton::Left,
                    ..
                }
            )
        });
        let overridden = clicked && self.tab_follows();
        if overridden {
            self.cancel();
        }
        overridden
    }

    /// The field that had the focus as this frame began.
    pub(super) fn belongs_to(&mut self, focus: Option<Id>) {
        self.target = focus;
    }

    /// The Tabs of the last frame, to be given their fields.
    pub(super) fn take_tabs(&mut self) -> Vec<(bool, Vec<Event>)> {
        core::mem::take(&mut self.tabs)
    }

    /// The field the last queued Tab goes to.
    pub(super) fn last_target(&self) -> Option<Id> {
        self.queue.back().map(|(id, _)| *id)
    }

    pub(super) fn push(&mut self, id: Id, values: Vec<Event>) {
        self.queue.push_back((id, values));
    }

    /// Move on to the next queued field: its values are this frame's.
    pub(super) fn next(&mut self) -> Option<Id> {
        let (id, values) = self.queue.pop_front()?;
        self.events = values;
        self.target = Some(id);
        Some(id)
    }

    /// Whether a Tab is still to move the focus on.
    pub(super) fn tab_follows(&self) -> bool {
        !self.tabs.is_empty() || !self.queue.is_empty()
    }

    /// Forget the Tabs not yet acted on and what was typed behind them.
    pub(super) fn cancel(&mut self) {
        self.tabs.clear();
        self.queue.clear();
    }

    /// Forget the values waiting for a field unless `keep` holds for it. The Tabs
    /// stay: the focus still goes where the user sent it.
    pub(super) fn drop_queued(&mut self, keep: impl Fn(Id) -> bool) {
        for (id, values) in &mut self.queue {
            if !keep(*id) {
                values.clear();
            }
        }
    }

    /// Forget all waiting values, those behind a Tab without a field yet included.
    pub(super) fn drop_waiting(&mut self) {
        self.drop_queued(|_| false);
        for (_, values) in &mut self.tabs {
            values.clear();
        }
    }

    /// Whether a click has taken the keys typed before it away from `id`.
    pub(super) fn before_click(&self, id: Id) -> Range<usize> {
        match self.click {
            Some(at) if self.target == Some(id) => 0..at,
            _ => 0..0,
        }
    }

    /// The events left for the field that has the focus, if that is `id`.
    pub(super) fn after_click(&self, id: Id) -> Range<usize> {
        match self.click {
            Some(at) => at..self.events.len(),
            None if self.target.is_none_or(|target| target == id) => 0..self.events.len(),
            None => 0..0,
        }
    }

    /// Whether an Escape of this frame was typed at another field than `id`.
    pub(super) fn escaped_elsewhere(&self, id: Id) -> bool {
        let escape = |event: &Event| {
            matches!(
                event,
                Event::KeyPress {
                    key: Key::Escape,
                    ..
                }
            )
        };
        self.click
            .is_some_and(|at| self.target != Some(id) && !self.events[at..].iter().any(escape))
    }

    pub(super) fn has_text(&self, id: Id, focused: bool) -> bool {
        let typed = |span: Range<usize>| {
            self.events[span].iter().any(
                |event| matches!(event, Event::Text { text } if text.chars().any(|c| !c.is_control())),
            )
        };
        typed(self.before_click(id)) || focused && typed(self.after_click(id))
    }

    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        match self.clipboard.as_mut() {
            Some(clipboard) => Ok(clipboard),
            None => unreachable!("clipboard initialized above"),
        }
    }

    /// Apply the events of `span`. IME commits go in only with `takes_commit`.
    pub(super) fn edit(
        &mut self,
        span: Range<usize>,
        text: &mut String,
        state: &mut TextEdit,
        takes_commit: bool,
    ) -> (bool, bool) {
        let mut chars: Vec<char> = text.chars().collect();
        state.cursor = state.cursor.min(chars.len());
        state.anchor = state.anchor.min(chars.len());
        let mut submitted = false;
        // Events must keep their order: select-all followed by typing replaces the
        // selection even when both arrive before a single rendered frame.
        for index in span {
            match self.events[index].clone() {
                Event::Text { text } => {
                    replace(&mut chars, state, &text);
                }
                Event::Ime(ImeEvent::Commit(text)) => {
                    if takes_commit && !text.is_empty() {
                        replace(&mut chars, state, &text);
                    }
                }
                Event::KeyPress { key, modifiers, .. } => {
                    let selected = state.selection();
                    if modifiers.ctrl && !modifiers.alt {
                        match key {
                            Key::A => {
                                state.anchor = 0;
                                state.cursor = chars.len();
                            }
                            Key::C | Key::X if !selected.is_empty() => {
                                let copied: String = chars[selected].iter().collect();
                                match self
                                    .clipboard()
                                    .and_then(|clipboard| clipboard.set_text(copied))
                                {
                                    Ok(()) => {
                                        if key == Key::X {
                                            replace(&mut chars, state, "");
                                        }
                                    }
                                    Err(error) => tracing::warn!(%error, "Could not copy text"),
                                }
                            }
                            Key::V => match self.clipboard().and_then(arboard::Clipboard::get_text)
                            {
                                Ok(pasted) if !pasted.is_empty() => {
                                    replace(&mut chars, state, &pasted);
                                }
                                Ok(_) | Err(arboard::Error::ContentNotAvailable) => {}
                                Err(error) => tracing::warn!(%error, "Could not paste text"),
                            },
                            _ => {}
                        }
                        continue;
                    }
                    match key {
                        Key::Backspace | Key::Delete if !selected.is_empty() => {
                            replace(&mut chars, state, "");
                        }
                        Key::Backspace if state.cursor > 0 => {
                            state.anchor = state.cursor - 1;
                            replace(&mut chars, state, "");
                        }
                        Key::Delete if state.cursor < chars.len() => {
                            state.anchor = state.cursor + 1;
                            replace(&mut chars, state, "");
                        }
                        Key::Left => {
                            let cursor = if !modifiers.shift && !selected.is_empty() {
                                selected.start
                            } else {
                                state.cursor.saturating_sub(1)
                            };
                            state.move_to(cursor, modifiers.shift);
                        }
                        Key::Right => {
                            let cursor = if !modifiers.shift && !selected.is_empty() {
                                selected.end
                            } else {
                                (state.cursor + 1).min(chars.len())
                            };
                            state.move_to(cursor, modifiers.shift);
                        }
                        Key::Home => state.move_to(0, modifiers.shift),
                        Key::End => state.move_to(chars.len(), modifiers.shift),
                        Key::Enter => submitted = true,
                        Key::Escape => break,
                        _ => {}
                    }
                }
                _ => unreachable!("only editing events are retained"),
            }
        }
        let edited: String = chars.iter().collect();
        let changed = *text != edited;
        if changed {
            *text = edited;
        }
        (changed, submitted)
    }
}

/// `Some(backward)` for a Tab that moves between fields.
fn tab_direction(event: &Event) -> Option<bool> {
    match event {
        Event::KeyPress {
            key: Key::Tab,
            modifiers,
            ..
        } if !modifiers.ctrl && !modifiers.alt => Some(modifiers.shift),
        _ => None,
    }
}

fn replace(chars: &mut Vec<char>, state: &mut TextEdit, text: &str) {
    let inserted: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
    // Empty clipboard or filtered control characters must not erase a selection.
    if !text.is_empty() && inserted.is_empty() {
        return;
    }
    let selected = state.selection();
    let cursor = selected.start + inserted.len();
    drop(chars.splice(selected, inserted));
    state.move_to(cursor, false);
}
