use super::*;
use crate::catalog::{Catalog, Entry};
use crate::library::Library;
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

pub(super) unsafe fn selection_units(input: HWND) -> Bytes<usize> {
    let mut a = 0u32;
    let mut b = 0u32;
    SendMessageW(
        input,
        EM_GETSEL,
        &mut a as *mut _ as usize,
        &mut b as *mut _ as isize,
    );
    a as usize..b as usize
}

pub(super) unsafe fn selection(input: HWND, text: &str) -> Option<Bytes<usize>> {
    let range = selection_units(input);
    Some(byte_index(text, range.start)?..byte_index(text, range.end)?)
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
            }
            delete_range(input, &text, range);
        }
        _ => return false,
    }
    true
}

pub(super) unsafe fn delete_range(input: HWND, text: &str, range: Bytes<usize>) {
    SendMessageW(
        input,
        EM_SETSEL,
        text[..range.start].encode_utf16().count(),
        text[..range.end].encode_utf16().count() as isize,
    );
    SendMessageW(input, EM_REPLACESEL, 1, wide("").as_ptr() as isize);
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
        Self::phrase(text, range, name)
    }
    fn phrase(text: &str, range: &Bytes<usize>, name: &str) -> Option<Self> {
        if name.trim().is_empty() || name.chars().any(char::is_control) {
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
        library: &Library,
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
            library.known(&catalog.items[i])
                && valid(name)
                && name.to_lowercase().starts_with(&prefix)
                && seen.insert(name.as_str())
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
        let mut library = Library::default();
        library.picked(&[&catalog.items[0], &catalog.items[1]]);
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
                let i = c.complete(input, &catalog, &library, reverse).unwrap();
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
            assert!(c.complete(input, &catalog, &library, false).is_none());
            assert_eq!(read(input), "unmatched");
            DestroyWindow(input);
        }
    }
}

#[derive(Default)]
pub(super) struct Suggestions {
    token: Option<(Bytes<usize>, String)>,
    ids: Vec<usize>,
    list: Option<commands::List>,
    people: Vec<Person>,
    last_author_seq: Option<u64>,
    selected: usize,
    revision: Option<u64>,
    dismissed: bool,
}

fn current_word(text: &str, caret: Bytes<usize>) -> Option<&str> {
    if !caret.is_empty() || text[caret.end..].starts_with(|c: char| !c.is_whitespace()) {
        return None;
    }
    text[..caret.start].rsplit(char::is_whitespace).next()
}

struct Person {
    mention: String,
    color: u32,
    detail: String,
}

fn handle_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '·')
}

// Complete only the argument under the caret. A missing @ is implicit
// in the user slot, but never added to the draft until a name is chosen.
fn argument(
    text: &str,
    caret: Bytes<usize>,
) -> Option<(Bytes<usize>, String, Option<commands::List>)> {
    let word = current_word(text, caret.clone())?;
    let start = caret.start - word.len();
    if let Some(reason) = commands::reason_prefix(&text[..caret.start]) {
        // Never replace an existing reason when editing earlier arguments.
        if !text[caret.start..].trim().is_empty() {
            return None;
        }
        return Some((
            caret.start - reason.len()..caret.start,
            reason.to_lowercase(),
            Some(commands::List::Reason),
        ));
    }
    let mut args = text[..start].split_whitespace();
    match (args.next()?, args.next(), args.next()) {
        ("/timeout" | "/ban", None, None) => {
            let query = word.strip_prefix('@').unwrap_or(word);
            query.chars().all(handle_char).then(|| {
                (
                    start..caret.start,
                    format!("@{}", query.to_lowercase()),
                    None,
                )
            })
        }
        ("/timeout", Some(user), None) if commands::valid_user(user) => Some((
            start..caret.start,
            word.to_ascii_lowercase(),
            Some(commands::List::Duration),
        )),
        _ => None,
    }
}

fn command_word(text: &str, caret: Bytes<usize>) -> Option<(Bytes<usize>, String)> {
    let word = current_word(text, caret.clone())?;
    let start = caret.start - word.len();
    if !text[..start].trim().is_empty()
        || !word
            .strip_prefix('/')?
            .bytes()
            .all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    Some((start..caret.start, word.to_ascii_lowercase()))
}

fn mention_word(text: &str, caret: Bytes<usize>) -> Option<(Bytes<usize>, String)> {
    let word = current_word(text, caret.clone())?;
    let query = word.strip_prefix('@')?;
    (query.len() <= 256 && query.chars().all(handle_char))
        .then(|| (caret.start - word.len()..caret.start, word.to_lowercase()))
}

// Snapshot the current send channel's buffered authors while choosing. Reordering
// on every new chat message would move the target under the cursor.
fn people<'a>(lines: impl Iterator<Item = &'a Line>, query: &str) -> Vec<Person> {
    let mut seen = HashSet::new();
    let mut matches = Vec::new();
    for line in lines {
        if line.local_echo || line.name.is_empty() {
            continue;
        }
        let display = line.name.trim_start_matches('@');
        let login = line.sender_login.trim_start_matches('@');
        let handle = if login.is_empty() || display.eq_ignore_ascii_case(login) {
            display
        } else {
            login
        };
        if handle.is_empty() || handle.len() > 256 || !handle.chars().all(handle_char) {
            continue;
        }
        let key = handle.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let alias = if display != handle {
            display.to_lowercase()
        } else {
            String::new()
        };
        let rank = if query.is_empty() || key == query || alias == query {
            0
        } else if key.starts_with(query) || alias.starts_with(query) {
            1
        } else if key.contains(query) || alias.contains(query) {
            2
        } else {
            continue;
        };
        let detail = if display != handle {
            display
        } else if line.moderator {
            "Moderator"
        } else if line.subscriber {
            "Subscriber"
        } else {
            ""
        };
        matches.push((
            rank,
            Person {
                mention: format!("@{handle}"),
                color: replies::name_color(line),
                detail: detail.into(),
            },
        ));
    }
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, person)| person).collect()
}

fn emote_word(text: &str, caret: Bytes<usize>) -> Option<(Bytes<usize>, String)> {
    let word = current_word(text, caret.clone())?;
    if !(3..=256).contains(&word.len())
        || !word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-+".contains(&b))
    {
        return None;
    }
    Some((
        caret.start - word.len()..caret.start,
        word.to_ascii_lowercase(),
    ))
}

fn emote_matches(catalog: &Catalog, library: &Library, query: &str) -> Vec<usize> {
    let mut ids = catalog.matches(query, None);
    let mut seen = HashSet::new();
    ids.retain(|&id| {
        let name = &catalog.items[id].name;
        valid(name)
            && name.to_ascii_lowercase().starts_with(query)
            && library.known(&catalog.items[id])
            && seen.insert(name.as_str())
    });
    // The catalog already ranks prefixes above substrings and local above global.
    ids.sort_by_key(|&id| !catalog.items[id].name.eq_ignore_ascii_case(query));
    ids
}

fn shortcode(text: &str, caret: Bytes<usize>) -> Option<(Bytes<usize>, String)> {
    let word = current_word(text, caret.clone())?;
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
    fn entry<'a>(&self, room: Option<&'a Room>, row: usize) -> Option<&'a Entry> {
        if self.list.is_some() {
            return None;
        }
        let id = *self.ids.get(row)?;
        if let Some(revision) = self.revision {
            let catalog = &room?.catalog;
            if revision != catalog.revision {
                return None;
            }
            catalog.items.get(id)
        } else {
            grid::EMOJI.get(id)
        }
    }
    pub(super) fn dismiss(&mut self) {
        self.ids.clear();
        self.people.clear();
        self.dismissed = true;
    }

    pub(super) fn visible(&self) -> bool {
        self.len() != 0
    }

    fn len(&self) -> usize {
        self.ids.len() + self.people.len()
    }

    fn layout(&self, w: i32, h: i32) -> (i32, i32, i32, usize, usize) {
        let count = self
            .len()
            .min(5)
            .min(((h - composer_height() - chrome::HEIGHT - 48) / ROW).max(0) as usize);
        let first = (self.selected + 1).saturating_sub(count);
        let height = count as i32 * ROW + 40;
        (
            (w - 16).min(470),
            h - composer_height() - 6 - height,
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
            && !self.replaying()
            && !self.panel.open
            && !self.picker.open
            && self.card.is_none()
    }

    pub(super) unsafe fn refresh_suggestions(&mut self) -> bool {
        let room = self.rooms.get(self.active);
        let catalog = room.map(|room| &room.catalog);
        let mut revision = None;
        let mut list = None;
        let token = if self.can_suggest() && GetWindowTextLengthW(self.input) > 0 {
            let text = read(self.input);
            selection(self.input, &text).and_then(|caret| {
                if room.is_some_and(|r| r.site == Site::Twitch) {
                    if let Some(command) = command_word(&text, caret.clone()) {
                        list = Some(commands::List::Commands);
                        return Some(command);
                    }
                    if let Some((range, query, kind)) = argument(&text, caret.clone()) {
                        list = kind;
                        return Some((range, query));
                    }
                }
                mention_word(&text, caret.clone())
                    .or_else(|| shortcode(&text, caret.clone()))
                    .or_else(|| {
                        let word = emote_word(&text, caret)?;
                        revision = Some(catalog?.revision);
                        Some(word)
                    })
            })
        } else {
            None
        };
        let menu = &mut self.suggestions;
        let same = menu.list == list
            && menu.token == token
            && menu.revision.is_some() == revision.is_some();
        let mention = token
            .as_ref()
            .filter(|_| list.is_none())
            .and_then(|(_, query)| query.strip_prefix('@'));
        let latest = mention
            .and(room)
            .and_then(|r| r.held.back().or_else(|| r.lines.back()))
            .map(|line| line.seq);
        if same
            && (menu.dismissed
                || (menu.revision == revision
                    && (menu.visible() || menu.last_author_seq == latest)))
        {
            return false;
        }
        let visible = menu.visible();
        let previous = if same {
            menu.ids.get(menu.selected).copied()
        } else {
            None
        };
        menu.dismissed = false;
        menu.revision = revision;
        menu.list = list;
        menu.last_author_seq = latest;
        menu.people = match (mention, room) {
            (Some(query), Some(r)) => {
                people(r.held.iter().rev().chain(r.lines.iter().rev()), query)
            }
            _ => Vec::new(),
        };
        menu.ids = match (&token, list, revision, catalog) {
            _ if mention.is_some() => Vec::new(),
            (Some((_, query)), Some(kind), _, _) => kind.matches(query, &self.prefs),
            (Some((_, query)), None, Some(_), Some(catalog)) => {
                emote_matches(catalog, &self.library, query)
            }
            (Some((_, query)), None, None, _) => {
                let mut ids = grid::emoji_matches(query);
                ids.retain(|&id| self.library.known(&grid::EMOJI[id]));
                ids.truncate(12);
                ids
            }
            _ => Vec::new(),
        };
        menu.selected = previous
            .and_then(|id| menu.ids.iter().position(|&i| i == id))
            .unwrap_or(0);
        menu.token = token;
        visible || menu.visible()
    }

    pub(super) unsafe fn suggestion_key(&mut self, k: u32) -> bool {
        if self.refresh_suggestions() {
            self.update();
        }
        let menu = &mut self.suggestions;
        let n = menu.len();
        if n == 0 {
            return false;
        }
        match k {
            38 => menu.selected = (menu.selected + n - 1) % n,
            40 => menu.selected = (menu.selected + 1) % n,
            27 => menu.dismiss(), // Keep the token so a timer cannot reopen it.
            9 => {
                let entry = menu.entry(self.rooms.get(self.active), menu.selected);
                let Some(name) = menu
                    .people
                    .get(menu.selected)
                    .map(|p| p.mention.as_str())
                    .or_else(|| entry.map(|e| e.name.as_str()))
                    .or_else(|| {
                        menu.list
                            .and_then(|kind| kind.row(menu.ids[menu.selected], &self.prefs))
                            .map(|row| row.0)
                    })
                else {
                    return false;
                };
                let text = read(self.input);
                let (range, query) = menu.token.as_ref().unwrap();
                let edit = if menu.list == Some(commands::List::Reason) {
                    Edit::phrase(&text, range, name)
                } else {
                    Edit::new(&text, range, name)
                };
                if let Some(edit) = edit
                    && edit.apply(self.input, &text, range)
                {
                    self.completion.last = if menu.revision.is_some() {
                        Some((query.clone(), edit))
                    } else {
                        None
                    };
                    self.history.reset();
                    if let Some(entry) = entry {
                        self.library.picked(&[entry]);
                    }
                    let reason = menu.list == Some(commands::List::Reason);
                    *menu = Default::default();
                    self.refresh_suggestions();
                    if reason {
                        self.suggestions.dismiss();
                    }
                }
            }
            _ => return false,
        }
        self.update();
        true
    }

    pub(super) unsafe fn suggestion_wheel(&mut self, delta: i32) -> bool {
        if !self.suggestions.visible() || !self.can_suggest() || delta == 0 {
            return false;
        }
        let mut cursor = POINT::default();
        let mut bounds = RECT::default();
        GetCursorPos(&mut cursor);
        ScreenToClient(self.hw, &mut cursor);
        GetClientRect(self.hw, &mut bounds);
        let (width, top, height, ..) = self.suggestions.layout(bounds.right, bounds.bottom);
        (8..8 + width).contains(&cursor.x)
            && (top..top + height).contains(&cursor.y)
            && self.suggestion_key(if delta > 0 { 38 } else { 40 })
    }

    pub(super) unsafe fn suggestion_click(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        if !self.suggestions.visible() || !self.can_suggest() {
            return false;
        }
        let (width, top, height, first, count) = self.suggestions.layout(w, h);
        if !(8..8 + width).contains(&x) || !(top..top + height).contains(&y) {
            self.suggestions.dismiss();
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
        let header = if let Some(list) = menu.list {
            match list {
                commands::List::Commands => "Commands",
                commands::List::Duration => "Timeout duration",
                commands::List::Reason => "Reason (optional)",
            }
            .into()
        } else if !menu.people.is_empty() {
            format!("People   {} / {}", menu.selected + 1, menu.len())
        } else if menu.revision.is_some() {
            format!("Emotes   {} / {}", menu.selected + 1, menu.ids.len())
        } else {
            "Emoji".into()
        };
        label(dc, 22, top, width - 230, 34, &header, WHITE, false);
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
            if i == menu.selected {
                round(dc, 14, y, width - 12, ROW, 6, 0x303139, 0x303139);
                rect(dc, 14, y + 6, 3, ROW - 12, ACCENT);
            }
            SelectObject(dc, self.body_font);
            if let Some(list) = menu.list {
                let Some((command, hint)) = list.row(menu.ids[i], &self.prefs) else {
                    continue;
                };
                if list == commands::List::Reason {
                    label(
                        dc,
                        26,
                        y,
                        width - 38,
                        ROW,
                        command,
                        if i == menu.selected { ACCENT } else { WHITE },
                        false,
                    );
                    continue;
                }
                SelectObject(dc, self.small);
                label(
                    dc,
                    26,
                    y,
                    106,
                    ROW,
                    command,
                    if i == menu.selected { ACCENT } else { WHITE },
                    false,
                );
                SelectObject(dc, self.body_font);
                label(dc, 136, y, width - 144, ROW, &hint, MUTED, false);
                continue;
            }
            if let Some(person) = menu.people.get(i) {
                glyph::user(dc, 37, y + ROW / 2, 10, person.color);
                let split = if person.detail.is_empty() {
                    width
                } else {
                    width * 3 / 5
                };
                SelectObject(dc, self.small);
                label(
                    dc,
                    58,
                    y,
                    split - 62,
                    ROW,
                    &person.mention,
                    person.color,
                    false,
                );
                if !person.detail.is_empty() {
                    SelectObject(dc, self.body_font);
                    label(
                        dc,
                        split,
                        y,
                        width - split - 12,
                        ROW,
                        &person.detail,
                        MUTED,
                        false,
                    );
                }
                continue;
            }
            let Some(entry) = menu.entry(self.rooms.get(self.active), i) else {
                continue;
            };
            let name = &entry.name;
            picker::image(
                dc,
                &mut self.cache,
                &mut self.emoji,
                entry,
                37,
                y + ROW / 2,
                28,
                &mut self.animating,
            );
            if menu.revision.is_some() {
                label(dc, 62, y, width - 155, ROW, name, WHITE, false);
                label(
                    dc,
                    width - 78,
                    y,
                    76,
                    ROW,
                    entry.provider.label(),
                    MUTED,
                    true,
                );
                continue;
            }
            let Some(e) = emojis::get(name) else { continue };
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

#[test]
fn emote_suggestions_rank_and_deduplicate_without_capping_results() {
    use crate::catalog::Provider::*;
    let mut catalog = Catalog::default();
    let entry = |name: &str, provider| Entry {
        name: name.into(),
        provider,
        url: format!("fixture:{name}"),
        channel: provider == Seven,
    };
    catalog.extend(vec![
        entry("widePepe", Seven),
        entry("Pepe", Twitch),
        entry("pepeJam", Seven),
        entry("pepeJam", Twitch),
    ]);
    catalog.extend(
        (0..20)
            .map(|i| entry(&format!("pepeZ{i}"), Seven))
            .collect(),
    );
    let mut lib = Library::default();
    lib.used(&catalog.items[1]);
    assert!(emote_matches(&catalog, &lib, "pepe").is_empty());
    lib.picked(&catalog.items.iter().collect::<Vec<_>>());
    let ids = emote_matches(&catalog, &lib, "pepe");
    assert_eq!(ids.len(), 22);
    assert_eq!(&ids[..2], &[1, 2]);
    assert!(!ids.contains(&0));
    for name in ["NotATK", "pastaThat", "RoxyPotato"] {
        let item = entry(name, Twitch);
        lib.picked(&[&item]);
        catalog.extend(vec![item]);
    }
    assert!(emote_matches(&catalog, &lib, "tat").is_empty());
    for text in ["pe", "@pepe", "https://pepe", ":cry", "/pepe"] {
        assert!(emote_word(text, text.len()..text.len()).is_none());
    }
}

#[test]
fn mention_candidates_are_unique_and_ranked_by_match_then_recency() {
    let lines = [
        Line::note("system"),
        Line::outgoing_echo("self", "local".into()),
        Line {
            name: "WideBlue".into(),
            ..Default::default()
        },
        Line {
            name: "BlueJay".into(),
            ..Default::default()
        },
        Line {
            name: "bluejay".into(),
            ..Default::default()
        },
        Line {
            name: "青空".into(),
            sender_login: "blue".into(),
            ..Default::default()
        },
        Line {
            name: "@BlueSky".into(),
            ..Default::default()
        },
        Line {
            name: "Invalid handle".into(),
            ..Default::default()
        },
    ];
    let names = |query| {
        people(lines.iter(), query)
            .into_iter()
            .map(|p| p.mention)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["@WideBlue", "@BlueJay", "@blue", "@BlueSky"]);
    assert_eq!(
        names("blue"),
        ["@blue", "@BlueJay", "@BlueSky", "@WideBlue"]
    );
    assert_eq!(names("青"), ["@blue"]);
    assert_eq!(mention_word("hi @", 4..4), Some((3..4, "@".to_owned())));
    for text in ["email@blue", "@@", "@bad!", "https://site/@blue"] {
        assert!(mention_word(text, text.len()..text.len()).is_none());
    }
    assert!(mention_word("@blue", 2..2).is_none());
    assert!(mention_word("@blue", 0..5).is_none());
}

#[test]
fn slash_commands_only_at_draft_start() {
    for text in ["in /me", "https://", "/ban @x", "//", "/timeout 30"] {
        assert!(command_word(text, text.len()..text.len()).is_none());
    }
    assert_eq!(
        command_word("  /TI @user", 5..5),
        Some((2..5, "/ti".into()))
    );
}
