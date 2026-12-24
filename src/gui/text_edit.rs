//! Single-line widget editing and clipboard input.

use std::ops::Range;

use crate::window::event::{Event, ImeEvent, Key};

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
    events: Vec<Event>,
    /// How many of `events` were carried over from the previous frame.
    carried: usize,
    /// Events typed after a Tab: they belong to the field it moves to.
    deferred: Vec<Event>,
    // Keep ownership alive so other Linux applications can request copied text.
    clipboard: Option<arboard::Clipboard>,
}

impl TextInput {
    pub(super) fn update(&mut self, events: &[Event]) {
        self.events.clear();
        // Typing that waited for a field does not follow a click to another one.
        if events
            .iter()
            .any(|event| matches!(event, Event::MousePress { .. }))
        {
            self.deferred.clear();
        }
        self.carried = self.deferred.len();
        self.events.append(&mut self.deferred);
        self.events.extend(
            events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        Event::KeyPress { .. }
                            | Event::Text { .. }
                            | Event::Ime(ImeEvent::Commit(_))
                    )
                })
                .cloned(),
        );
        if let Some(at) = self.events.iter().position(|e| tab_direction(e).is_some()) {
            self.deferred = self.events.split_off(at + 1);
            self.carried = self.carried.min(self.events.len());
        }
    }

    /// Forget the values waiting behind a Tab. The Tabs stay: the focus still goes
    /// where the user sent it.
    pub(super) fn drop_deferred_values(&mut self) {
        self.deferred.retain(|event| tab_direction(event).is_some());
    }

    /// [`Self::drop_carried`], keeping its Tab.
    pub(super) fn drop_carried_values(&mut self) {
        let carried = core::mem::take(&mut self.carried);
        let tabs: Vec<Event> = self
            .events
            .drain(..carried)
            .filter(|event| tab_direction(event).is_some())
            .collect();
        self.carried = tabs.len();
        drop(self.events.splice(..0, tabs));
    }

    /// Forget what was typed behind this frame's Tab.
    pub(super) fn drop_deferred(&mut self) {
        self.deferred.clear();
    }

    /// Forget the input carried over from the previous frame.
    pub(super) fn drop_carried(&mut self) {
        drop(self.events.drain(..core::mem::take(&mut self.carried)));
    }

    pub(super) fn has_text(&self) -> bool {
        self.events.iter().any(
            |event| matches!(event, Event::Text { text } if text.chars().any(|c| !c.is_control())),
        )
    }

    /// This frame's Tab (`false`) or Shift+Tab (`true`).
    pub(super) fn tab(&self) -> Option<bool> {
        self.events.last().and_then(tab_direction)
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

    /// Apply this frame's events. IME commits go in only with `takes_commit`.
    pub(super) fn edit(
        &mut self,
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
        for index in 0..self.events.len() {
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

#[cfg(test)]
mod tests {
    use super::{Event, Key, TextInput};
    use crate::window::event::Modifiers;

    fn text(text: &str) -> Event {
        Event::Text { text: text.into() }
    }

    #[test]
    fn carried_input_is_dropped_once() {
        let mut input = TextInput::default();
        let tab = Event::KeyPress {
            key: Key::Tab,
            modifiers: Modifiers::default(),
            handled: false,
        };
        input.update(&[tab, text("a")]);
        input.update(&[text("b")]);
        input.drop_carried();
        input.drop_carried();
        assert!(matches!(input.events.as_slice(), [Event::Text { text }] if text == "b"));
    }
}
