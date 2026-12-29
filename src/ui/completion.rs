use super::*;
use crate::catalog::Catalog;
use std::{collections::HashSet, ops::Range as Bytes};

const EM_GETSEL: u32 = 0xb0;
const EM_SETSEL: u32 = 0xb1;
const EM_REPLACESEL: u32 = 0xc2;

// EDIT uses UTF-16 code units. Keep ranges in UTF-8 bytes everywhere except
// at the window boundary, and reject positions in the middle of a surrogate.
fn byte_index(text: &str, units: usize) -> Option<usize> {
    let mut pos = 0;
    for (i, c) in text.char_indices() {
        if pos == units {
            return Some(i);
        }
        pos += c.len_utf16();
    }
    (pos == units).then_some(text.len())
}

unsafe fn selection(input: HWND, text: &str) -> Option<Bytes<usize>> {
    let mut a = 0u32;
    let mut b = 0u32;
    SendMessageW(
        input,
        EM_GETSEL,
        &mut a as *mut _ as usize,
        &mut b as *mut _ as isize,
    );
    Some(byte_index(text, a as usize)?..byte_index(text, b as usize)?)
}

// Single-line Win32 EDIT lacks select-all and reliable word deletion.
pub(super) unsafe fn shortcut(input: HWND, key: u32) -> bool {
    match key {
        65 => {
            SendMessageW(input, EM_SETSEL, 0, -1);
        }
        8 | 46 => {
            let text = read(input);
            let Some(mut range) = selection(input, &text) else {
                return true;
            };
            if range.is_empty() {
                if key == 8 {
                    let left = text[..range.start].trim_end();
                    range.start = left.trim_end_matches(|c: char| !c.is_whitespace()).len();
                } else {
                    let right = &text[range.end..];
                    range.end = text.len()
                        - right
                            .trim_start()
                            .trim_start_matches(|c: char| !c.is_whitespace())
                            .len();
                }
                if range.is_empty() {
                    return true;
                }
                SendMessageW(
                    input,
                    EM_SETSEL,
                    text[..range.start].encode_utf16().count(),
                    text[..range.end].encode_utf16().count() as isize,
                );
            }
            SendMessageW(input, EM_REPLACESEL, 1, wide("").as_ptr() as isize);
        }
        _ => return false,
    }
    true
}

pub(super) unsafe fn check_shortcuts(input: HWND) {
    let text = "hello 🦀 world";
    set(input, text);
    assert!(shortcut(input, 65));
    assert_eq!(selection(input, text), Some(0..text.len()));
    SendMessageW(input, EM_SETSEL, 8, 8);
    assert!(shortcut(input, 8));
    assert_eq!(read(input), "hello  world");
    SendMessageW(input, WM_UNDO, 0, 0);
    assert_eq!(read(input), text);
    SendMessageW(input, EM_SETSEL, 5, 5);
    assert!(shortcut(input, 46));
    assert_eq!(read(input), "hello world");
    set(input, "");
}

fn valid(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| c.is_control() || c.is_whitespace())
}

struct Edit {
    replacement: String,
    result: String,
    token: Bytes<usize>,
    caret: usize,
}

impl Edit {
    fn new(text: &str, range: &Bytes<usize>, name: &str) -> Option<Self> {
        if !valid(name) {
            return None;
        }
        let left = &text[..range.start];
        let right = &text[range.end..];
        let mut replacement = String::new();
        if left.chars().next_back().is_some_and(|c| !c.is_whitespace()) {
            replacement.push(' ');
        }
        let start = left.len() + replacement.len();
        replacement.push_str(name);
        let token = start..start + name.len();
        // Reuse an existing separator, keeping the caret ready for the next emote.
        let caret = if let Some(c) = right.chars().next().filter(|c| c.is_whitespace()) {
            token.end + c.len_utf8()
        } else {
            replacement.push(' ');
            token.end + 1
        };
        let result = format!("{left}{replacement}{right}");
        if result.encode_utf16().count() > 900 {
            return None;
        }
        Some(Self {
            replacement,
            result,
            token,
            caret,
        })
    }

    unsafe fn apply(&self, input: HWND, text: &str, range: &Bytes<usize>) -> bool {
        let start = text[..range.start].encode_utf16().count();
        let end = text[..range.end].encode_utf16().count();
        SendMessageW(input, EM_SETSEL, start, end as isize);
        // Preserve native Ctrl+Z and generate no send/Enter event.
        SendMessageW(
            input,
            EM_REPLACESEL,
            1,
            wide(&self.replacement).as_ptr() as isize,
        );
        if read(input) != self.result {
            return false;
        }
        let next = self.result[..self.caret].encode_utf16().count();
        SendMessageW(input, EM_SETSEL, next, next as isize);
        true
    }
}

pub(super) unsafe fn insert(input: HWND, name: &str) -> bool {
    let text = read(input);
    let Some(range) = selection(input, &text) else {
        return false;
    };
    Edit::new(&text, &range, name).is_some_and(|edit| edit.apply(input, &text, &range))
}

#[derive(Default)]
pub(super) struct Completion {
    last: Option<(String, Edit)>,
}

impl Completion {
    pub(super) unsafe fn complete(
        &mut self,
        input: HWND,
        catalog: &Catalog,
        reverse: bool,
    ) -> Option<usize> {
        let text = read(input);
        let caret = selection(input, &text)?;
        if !caret.is_empty() {
            self.last = None;
            return None;
        }
        let (prefix, range, cycling) = match self.last.take() {
            Some((prefix, edit)) if edit.result == text && edit.caret == caret.start => {
                (prefix, edit.token, true)
            }
            _ => {
                let left = &text[..caret.start];
                let word = left.rsplit(char::is_whitespace).next()?;
                let prefix = word.strip_prefix(':').unwrap_or(word);
                if prefix.is_empty() {
                    return None;
                }
                (
                    prefix.to_lowercase(),
                    left.len() - word.len()..left.len(),
                    false,
                )
            }
        };
        // A catalog can gain entries between keystrokes. Resolve by name instead
        // of reusing stale indices, and skip identical codes from other providers.
        let mut seen = HashSet::new();
        let mut candidates = catalog.matches(&prefix, None);
        candidates.retain(|&i| {
            let name = &catalog.items[i].name;
            valid(name) && name.to_lowercase().starts_with(&prefix) && seen.insert(name.as_str())
        });
        if reverse {
            candidates.reverse();
        }
        let first = *candidates.first()?;
        let index = if cycling {
            candidates
                .iter()
                .skip_while(|&&i| catalog.items[i].name != text[range.clone()])
                .nth(1)
                .copied()
                .unwrap_or(first)
        } else {
            first
        };
        let edit = Edit::new(&text, &range, &catalog.items[index].name)?;
        if !edit.apply(input, &text, &range) {
            return None;
        }
        self.last = Some((prefix, edit));
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Entry, Provider};

    #[test]
    fn respects_utf16_selection_and_message_limit() {
        assert_eq!(byte_index("😄a", 1), None);
        assert_eq!(byte_index("😄a", 2), Some(4));
        let edit = Edit::new("😄abc🌙", &(4..7), "Kappa").unwrap();
        assert_eq!(edit.result, "😄 Kappa 🌙");
        assert!(Edit::new(&"😄".repeat(450), &(0..0), "Kappa").is_none());
        assert!(Edit::new("", &(0..0), "bad\nname").is_none());
    }

    #[test]
    fn native_completion_picker_and_cycling() {
        let mut catalog = Catalog::default();
        catalog.extend(
            ["Kappa", "Kappo", "OtherKappa"]
                .into_iter()
                .map(|name| Entry {
                    name: name.to_string(),
                    url: format!("https://example.com/{name}"),
                    provider: Provider::Twitch,
                    channel: false,
                })
                .collect(),
        );
        let mut c = Completion::default();
        unsafe {
            let input = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                null(),
                ES_AUTOHSCROLL as u32,
                0,
                0,
                400,
                30,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!input.is_null());
            set(input, "😄 :kA tail");
            SendMessageW(input, EM_SETSEL, 6, 6);
            for (reverse, name) in [(false, "Kappa"), (false, "Kappo"), (true, "Kappa")] {
                let i = c.complete(input, &catalog, reverse).unwrap();
                assert_eq!(catalog.items[i].name, name);
                assert_eq!(read(input), format!("😄 {name} tail"));
            }
            assert!(insert(input, "LUL"));
            assert!(insert(input, "Pog"));
            assert_eq!(read(input), "😄 Kappa LUL Pog tail");
            SendMessageW(input, EM_SETSEL, 3, 8);
            assert!(insert(input, "Kappo"));
            assert_eq!(read(input), "😄 Kappo LUL Pog tail");
            set(input, "unmatched");
            SendMessageW(input, EM_SETSEL, 9, 9);
            assert!(c.complete(input, &catalog, false).is_none());
            assert_eq!(read(input), "unmatched");
            DestroyWindow(input);
        }
    }
}

#[derive(Default)]
pub(super) struct Suggestions {
    token: Option<(Bytes<usize>, String)>,
    ids: Vec<usize>,
    selected: usize,
}

fn shortcode(text: &str, caret: Bytes<usize>) -> Option<(Bytes<usize>, String)> {
    if !caret.is_empty() || text[caret.end..].starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    let word = text[..caret.start].rsplit(char::is_whitespace).next()?;
    let query = word
        .strip_prefix(':')?
        .strip_suffix(':')
        .unwrap_or(&word[1..]);
    if !(2..=64).contains(&query.len())
        || !query
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
    {
        return None;
    }
    Some((
        caret.start - word.len()..caret.start,
        query.to_ascii_lowercase(),
    ))
}

const ROW: i32 = 36;
impl Suggestions {
    pub(super) fn visible(&self) -> bool {
        !self.ids.is_empty()
    }

    fn layout(&self, w: i32, h: i32) -> (i32, i32, i32, usize, usize) {
        let count = self
            .ids
            .len()
            .min(5)
            .min(((h - COMPOSER_HEIGHT - chrome::HEIGHT - 48) / ROW).max(0) as usize);
        let first = (self.selected + 1).saturating_sub(count);
        let height = count as i32 * ROW + 40;
        (
            (w - 16).min(470),
            h - COMPOSER_HEIGHT - 6 - height,
            height,
            first,
            count,
        )
    }
}

impl App {
    pub(super) unsafe fn can_suggest(&self) -> bool {
        (self.testing || GetFocus() == self.input)
            && !self.joining
            && !self.panel.open
            && !self.picker.open
            && self.card.is_none()
    }

    pub(super) unsafe fn refresh_suggestions(&mut self) -> bool {
        let token = if self.can_suggest() && GetWindowTextLengthW(self.input) >= 3 {
            let text = read(self.input);
            selection(self.input, &text).and_then(|caret| shortcode(&text, caret))
        } else {
            None
        };
        let menu = &mut self.suggestions;
        if menu.token == token {
            return false;
        }
        let visible = menu.visible();
        menu.selected = 0;
        menu.ids.clear();
        if let Some((_, query)) = &token {
            menu.ids = grid::emoji_matches(query);
            menu.ids.truncate(12);
        }
        menu.token = token;
        visible || menu.visible()
    }

    pub(super) unsafe fn suggestion_key(&mut self, k: u32) -> bool {
        if self.refresh_suggestions() {
            self.update();
        }
        let menu = &mut self.suggestions;
        let n = menu.ids.len();
        if n == 0 {
            return false;
        }
        match k {
            38 => menu.selected = (menu.selected + n - 1) % n,
            40 => menu.selected = (menu.selected + 1) % n,
            27 => menu.ids.clear(), // Keep the token so a timer cannot reopen it.
            9 => {
                let entry = &grid::EMOJI[menu.ids[menu.selected]];
                let text = read(self.input);
                let range = &menu.token.as_ref().unwrap().0;
                if Edit::new(&text, range, &entry.name)
                    .is_some_and(|edit| edit.apply(self.input, &text, range))
                {
                    self.completion = Default::default();
                    self.history.reset();
                    self.library.used(entry);
                    *menu = Default::default();
                }
            }
            _ => return false,
        }
        self.update();
        true
    }

    pub(super) unsafe fn suggestion_click(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        if !self.suggestions.visible() || !self.can_suggest() {
            return false;
        }
        let (width, top, height, first, count) = self.suggestions.layout(w, h);
        if !(8..8 + width).contains(&x) || !(top..top + height).contains(&y) {
            self.suggestions.ids.clear();
            self.update();
            return false;
        }
        let offset = y - top - 34;
        if (0..count as i32 * ROW).contains(&offset) && !self.refresh_suggestions() {
            self.suggestions.selected = first + (offset / ROW) as usize;
            self.suggestion_key(9);
        }
        true
    }

    pub(super) unsafe fn draw_suggestions(&mut self, dc: HDC, w: i32, h: i32) {
        let menu = &self.suggestions;
        if !menu.visible() {
            return;
        }
        let (width, top, height, first, count) = menu.layout(w, h);
        if count == 0 {
            return;
        }
        round(dc, 8, top, width, height, 10, 0x191a20, 0x42434d);
        SelectObject(dc, self.small);
        label(dc, 22, top, 70, 34, "Emoji", WHITE, false);
        label(
            dc,
            8 + width - 213,
            top,
            205,
            34,
            "↑ ↓  Choose     Tab  Insert",
            MUTED,
            true,
        );
        for i in first..first + count {
            let y = top + 34 + (i - first) as i32 * ROW;
            let name = &grid::EMOJI[menu.ids[i]].name;
            let Some(e) = emojis::get(name) else { continue };
            if i == menu.selected {
                round(dc, 14, y, width - 12, ROW, 6, 0x303139, 0x303139);
                rect(dc, 14, y + 6, 3, ROW - 12, ACCENT);
            }
            SelectObject(dc, self.body_font);
            if !self.emoji.draw(dc, name, 24, y + 5, 26) {
                label(dc, 22, y, 30, ROW, name, WHITE, true);
            }
            if let Some(code) = e.shortcodes().next() {
                let split = (width / 2).min(212);
                label(
                    dc,
                    62,
                    y,
                    split - 66,
                    ROW,
                    &format!(":{code}:"),
                    WHITE,
                    false,
                );
                label(
                    dc,
                    split + 6,
                    y,
                    width - split - 12,
                    ROW,
                    e.name(),
                    MUTED,
                    false,
                );
            } else {
                label(dc, 62, y, width - 68, ROW, e.name(), WHITE, false);
            }
        }
    }
}

#[test]
fn only_complete_standalone_shortcodes() {
    for text in [
        "https://example",
        "12:30",
        ":c",
        "hey:cry",
        ":cry!",
        "::cry",
    ] {
        assert!(shortcode(text, text.len()..text.len()).is_none());
    }
    assert!(shortcode(":cry", 1..4).is_none());
    assert!(shortcode(":crying", 4..4).is_none());
    assert_eq!(shortcode("hey :CRY:", 9..9), Some((4..9, "cry".into())));
}
