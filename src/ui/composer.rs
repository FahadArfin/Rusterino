//! Keep the native EDIT buffer authoritative for undo, copy, drafts and sending.
use super::*;
use crate::catalog::Entry;
use unicode_segmentation::UnicodeSegmentation;

thread_local! {
    // EDIT reports sorted endpoints and can lose direction after EM_SETSEL.
    // Keep the ordered byte positions only for our own Shift+Arrow selections.
    static SHIFT_RANGE: std::cell::Cell<Option<(usize,usize)>> = const {std::cell::Cell::new(None)};
    static PASTE: std::cell::RefCell<String> = const {std::cell::RefCell::new(String::new())};
}

pub(super) unsafe fn before(input: HWND, m: u32, w: usize) -> Option<usize> {
    if matches!(
        m,
        WM_LBUTTONDOWN
            | WM_KEYDOWN
            | WM_CHAR
            | WM_SETTEXT
            | WM_KILLFOCUS
            | WM_PASTE
            | WM_CUT
            | WM_UNDO
            | 0xb1
            | 0xc2
    ) {
        SHIFT_RANGE.set(None);
    }
    if m == WM_PASTE
        || (m == WM_CHAR && w == 22)
        || (m == WM_KEYDOWN && w == 45 && GetKeyState(16) < 0)
    {
        return completion::selection(input, &read(input)).map(|s| s.start);
    }
    None
}

pub(super) unsafe fn after(input: HWND, m: u32, start: Option<usize>) {
    if let Some(start) = start {
        let text = read(input);
        if let Some(caret) = completion::selection(input, &text)
            && caret.is_empty()
            && let Some(inserted) = text.get(start..caret.end)
            && !inserted.is_empty()
        {
            PASTE.with_borrow_mut(|s| *s = inserted.to_owned());
        }
    }
    match m {
        WM_KEYUP | WM_LBUTTONUP | WM_SETFOCUS | WM_KILLFOCUS | 0xb1 => {
            InvalidateRect(input, null(), 1);
        }
        _ => {}
    }
}

// Painting, navigation and deletion share boundaries, even while art loads.
fn inline_parts<'a>(
    room: &'a Room,
    library: &crate::library::Library,
    word: &str,
    terminated: bool,
    mut visit: impl FnMut(usize, &str, Option<&'a Entry>),
) {
    // Personal history limits suggestions, not completed codes. Prefer the
    // same art as chat when providers share a name.
    let matched = room
        .catalog
        .items
        .iter()
        .filter(|e| e.name == word)
        .filter(|e| terminated || library.known(e))
        .max_by_key(|e| (room.icons.get(word) == Some(&e.url), e.channel));
    if let Some(e) = matched {
        visit(0, word, Some(e));
    } else {
        let mut offset = 0;
        emoji::runs(word, |part, is_emoji| {
            if is_emoji {
                visit(offset, part, None);
            }
            offset += part.len();
        });
    }
}

impl App {
    pub(super) unsafe fn arrow_inline(&mut self, right: bool, shift: bool) -> bool {
        let Some(room) = self.rooms.get(self.active) else {
            return false;
        };
        let text = read(self.input);
        let Some(selection) = completion::selection(self.input, &text) else {
            return false;
        };
        let tracked = SHIFT_RANGE.get().filter(|&(anchor, active)| {
            shift && selection.start == anchor.min(active) && selection.end == anchor.max(active)
        });
        let (pos, anchor) = if let Some((anchor, active)) = tracked {
            (active, anchor)
        } else if !selection.is_empty() {
            if !shift {
                return false;
            }
            // EM_GETSEL sorts the endpoints. Let EDIT move once to identify
            // the active end, including after a mouse or keyboard selection.
            let before = completion::selection_units(self.input);
            SendMessageW(self.input, WM_KEYDOWN, if right { 39 } else { 37 }, 1);
            let after = completion::selection_units(self.input);
            if before == after {
                return true;
            }
            if before.start == after.start {
                (selection.end, selection.start)
            } else if before.end == after.end {
                (selection.start, selection.end)
            } else {
                return true;
            }
        } else {
            (selection.start, selection.start)
        };
        // Treat one trailing space as part of the token, just like Backspace.
        // Look at the complete word to avoid matching part of a longer name.
        let edge = if right {
            pos
        } else {
            text[..pos].strip_suffix(' ').map_or(pos, str::len)
        };
        let left = text[..edge]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let start = edge - left.len();
        let word = text[start..]
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let mut target = None;
        inline_parts(
            room,
            &self.library,
            word,
            start + word.len() < text.len(),
            |offset, part, _| {
                let from = start + offset;
                let to = from + part.len();
                if right && (from..to).contains(&pos) {
                    target = Some(to + usize::from(text[to..].starts_with(' ')));
                } else if !right && from < edge && edge <= to {
                    target = Some(from);
                }
            },
        );
        // Once we have set a directional selection, advance its moving edge
        // across ordinary text without splitting a Unicode character.
        if target.is_none() && tracked.is_some() {
            target = if right {
                text[pos..].graphemes(true).next().map(|g| pos + g.len())
            } else {
                text[..pos]
                    .grapheme_indices(true)
                    .next_back()
                    .map(|(i, _)| i)
            };
        }
        let Some(mut target) = target else {
            // An existing selection already moved by one native character.
            return !selection.is_empty();
        };
        // Shrinking a selection must stop at its anchor, even when the
        // original caret was just before the separator or inside the code.
        if (pos < anchor && target > anchor) || (pos > anchor && target < anchor) {
            target = anchor;
        }
        let units = text[..target].encode_utf16().count();
        let fixed = if shift {
            text[..anchor].encode_utf16().count()
        } else {
            units
        };
        SendMessageW(self.input, 0xb1, fixed, units as isize); // EM_SETSEL
        if shift && anchor != target {
            SHIFT_RANGE.set(Some((anchor, target)));
        }
        SendMessageW(self.input, 0xb7, 0, 0); // EM_SCROLLCARET
        self.completion = Default::default();
        if self.refresh_suggestions() {
            self.update();
        }
        true
    }

    pub(super) unsafe fn backspace_inline(&mut self) -> bool {
        let Some(room) = self.rooms.get(self.active) else {
            return false;
        };
        let text = read(self.input);
        let Some(caret) = completion::selection(self.input, &text).filter(|s| s.is_empty()) else {
            return false;
        };
        let left = &text[..caret.start];
        // Autocomplete puts the caret after one separator. Extra spaces
        // remain ordinary text and take one keystroke each.
        let end = left.strip_suffix(' ').unwrap_or(left).len();
        let prefix = text[..end]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        if prefix.is_empty() {
            return false;
        }
        let start = end - prefix.len();
        // Include the suffix so a caret inside a longer code stays editable.
        let word = text[start..].split_whitespace().next().unwrap_or_default();
        let mut remove = None;
        inline_parts(
            room,
            &self.library,
            word,
            start + word.len() < text.len(),
            |offset, part, _| {
                if start + offset + part.len() == end {
                    remove = Some(start + offset..caret.start);
                }
            },
        );
        let Some(range) = remove else { return false };
        completion::delete_range(self.input, &text, range);
        self.completion = Default::default();
        self.refresh_suggestions();
        self.update();
        true
    }

    pub(super) fn take_paste(&mut self) {
        let text = PASTE.take();
        if !text.is_empty() {
            self.learn_paste(&text);
        }
    }

    pub(super) fn learn_paste(&mut self, text: &str) {
        let Some(room) = self.rooms.get(self.active) else {
            return;
        };
        let mut items = Vec::new();
        for word in text.split_whitespace() {
            if let Some(e) = room.catalog.items.iter().find(|e| e.name == word) {
                items.push(e);
            } else {
                emoji::runs(word, |part, is_emoji| {
                    if is_emoji && let Some(e) = grid::EMOJI.iter().find(|e| e.name == part) {
                        items.push(e);
                    }
                });
            }
        }
        if !items.is_empty() {
            self.library.picked(&items);
            self.picker.dirty = true;
            self.suggestions = Default::default();
        }
    }

    pub(super) unsafe fn paint_inline(&mut self) {
        let dc = GetDC(self.input);
        if !dc.is_null() {
            HideCaret(self.input);
            self.draw_inline(dc);
            ShowCaret(self.input);
            ReleaseDC(self.input, dc);
        }
    }

    pub(super) unsafe fn draw_inline(&mut self, dc: HDC) -> usize {
        self.inline_waiting = false;
        self.inline_animating = false;
        let text = read(self.input);
        let Some(sel) = completion::selection(self.input, &text) else {
            return 0;
        };
        let Some(room) = self.rooms.get(self.active) else {
            return 0;
        };
        let mut bounds = RECT::default();
        GetClientRect(self.input, &mut bounds);
        let saved = SaveDC(dc);
        SelectObject(dc, SendMessageW(self.input, WM_GETFONT, 0, 0) as HFONT);
        let mut count = 0;
        let mut draw = |part: &str, entry: Option<&Entry>| {
            let start = part.as_ptr() as usize - text.as_ptr() as usize;
            let end = start + part.len();
            // Reveal the original code during selection or editing inside it.
            if sel.start < end && sel.end > start {
                return;
            }
            let pos =
                |i: usize| SendMessageW(self.input, 0xd6, text[..i].encode_utf16().count(), 0);
            let xy = pos(start);
            if xy == -1 {
                return;
            }
            let x = xy as i16 as i32;
            let mut size = SIZE::default();
            let chars = wide(part);
            GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32 - 1, &mut size);
            let next = pos(end);
            let width = if next == -1 {
                size.cx
            } else {
                next as i16 as i32 - x
            };
            if width < 8 || x >= bounds.right || x + width <= 0 {
                return;
            }
            let side = width.min(bounds.bottom).min(24);
            let cx = x + width / 2;
            let cy = bounds.bottom / 2;
            if let Some(e) = entry {
                let Some(b) = self.cache.get(&e.url) else {
                    self.inline_waiting = true;
                    return;
                };
                self.inline_animating |= b.animated();
                let scale = b.w.max(b.h).max(1);
                let (w, h) = ((b.w * side / scale).max(1), (b.h * side / scale).max(1));
                rect(dc, x, 0, width, bounds.bottom, FIELD);
                icon(dc, b, cx - w / 2, cy - h / 2, w, h);
            } else {
                if self.emoji.get(part, side as u32).is_none() {
                    return;
                }
                rect(dc, x, 0, width, bounds.bottom, FIELD);
                self.emoji
                    .draw(dc, part, cx - side / 2, cy - side / 2, side);
            }
            count += 1;
        };
        for word in text.split_whitespace() {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            inline_parts(
                room,
                &self.library,
                word,
                start + word.len() < text.len(),
                |_, part, entry| draw(part, entry),
            );
        }
        RestoreDC(dc, saved);
        self.cache.dispatch();
        count
    }
}
