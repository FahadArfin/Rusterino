use crate::chat::Line;
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point(pub u64, pub usize);
#[derive(Clone, Copy)]
pub struct Span {
    pub point: Point,
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub height: i32,
}
#[derive(Clone, Copy)]
pub struct Range(pub Point, pub Point);
impl Range {
    pub fn message(id: u64) -> Self {
        Self(Point(id, 1), Point(id, usize::MAX))
    }
    pub fn contains(&self, p: Point) -> bool {
        (self.0.min(self.1)..=self.0.max(self.1)).contains(&p)
    }
    pub fn text<'a>(&self, lines: impl IntoIterator<Item = &'a Line>) -> String {
        let start = self.0.min(self.1);
        let end = self.0.max(self.1);
        let mut parts = vec![];
        for line in lines
            .into_iter()
            .filter(|l| (start.0..=end.0).contains(&l.seq))
        {
            let mut part = String::new();
            if !line.name.is_empty() && self.contains(Point(line.seq, 0)) {
                part.push_str(&line.name);
                part.push(':');
            }
            let mut words = line
                .text
                .split_whitespace()
                .enumerate()
                .filter(|(i, _)| self.contains(Point(line.seq, i + 1)))
                .map(|(_, w)| w);
            if let Some(first) = words.next() {
                let last = words.last().unwrap_or(first);
                let base = line.text.as_ptr() as usize;
                let from = first.as_ptr() as usize - base;
                let to = last.as_ptr() as usize - base + last.len();
                if !part.is_empty() {
                    part.push(' ')
                }
                part.push_str(&line.text[from..to]);
            }
            if !part.is_empty() {
                parts.push(part)
            }
        }
        parts.join("\r\n")
    }
}
#[derive(Default)]
pub struct Selection {
    pub spans: Vec<Span>,
    pub range: Option<Range>,
    pub anchor: Option<(Point, i32, i32)>,
    pub text: String,
}
impl Selection {
    pub fn hit(&self, x: i32, y: i32) -> Option<Point> {
        self.spans
            .iter()
            .filter(|s| y >= s.top && y < s.top + s.height)
            .min_by_key(|s| (s.left - x).max(x - s.right).max(0))
            .map(|s| s.point)
    }
    pub fn drag(&mut self, x: i32, y: i32) {
        if let Some((start, sx, sy)) = self.anchor
            && ((sx - x).abs() >= 4 || (sy - y).abs() >= 4)
            && let Some(end) = self.hit(x, y)
        {
            self.range = Some(Range(start, end));
        }
    }
}

// Recall is local to the app. It never reads the system clipboard.
#[derive(Default)]
pub struct History {
    entries: VecDeque<String>,
    browsing: Option<(usize, String)>,
}
impl History {
    pub fn reset(&mut self) {
        self.browsing = None
    }
    pub fn remember(&mut self, s: &str) {
        let value = s.replace("\r\n", " ").replace(['\r', '\n', '\0'], " ");
        let value = value.trim();
        if value.is_empty() || value.encode_utf16().count() > 900 {
            return;
        }
        self.reset();
        self.entries.retain(|v| v != value);
        self.entries.push_front(value.into());
        self.entries.truncate(50);
    }
    pub fn recall(&mut self, older: bool, current: String) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        if let Some((i, _)) = &self.browsing
            && self.entries[*i] != current
        {
            self.reset()
        }
        let (idx, draft) = match (self.browsing.take(), older) {
            (None, true) => (0, current),
            (None, false) => return None,
            (Some((i, d)), true) => ((i + 1).min(self.entries.len() - 1), d),
            (Some((0, d)), false) => return Some(d),
            (Some((i, d)), false) => (i - 1, d),
        };
        self.browsing = Some((idx, draft));
        Some(self.entries[idx].clone())
    }
}

pub fn copy(owner: windows_sys::Win32::Foundation::HWND, text: &str) -> bool {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{DataExchange::*, Memory::*},
    };
    if text.is_empty() {
        return false;
    }
    let data: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        if mem.is_null() {
            return false;
        }
        let ptr = GlobalLock(mem);
        if ptr.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast(), data.len());
        GlobalUnlock(mem);
        if OpenClipboard(owner) == 0 {
            GlobalFree(mem);
            return false;
        }
        // CF_UNICODETEXT. Ownership passes to Windows on success.
        let ok = EmptyClipboard() != 0 && !SetClipboardData(13, mem).is_null();
        CloseClipboard();
        if !ok {
            GlobalFree(mem);
        }
        ok
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backwards_unicode_and_emotes() {
        let lines = VecDeque::from([
            Line {
                seq: 1,
                name: "One".into(),
                text: "hi 😃  Kappa".into(),
                ..Default::default()
            },
            Line {
                seq: 2,
                name: "Two".into(),
                text: "hello world".into(),
                ..Default::default()
            },
        ]);
        assert_eq!(Range::message(1).text(&lines), "hi 😃  Kappa");
        assert_eq!(
            Range(Point(2, 1), Point(1, 2)).text(&lines),
            "😃  Kappa\r\nTwo: hello"
        );
    }
    #[test]
    fn recall_restores_draft() {
        let mut h = History::default();
        for t in ["old", "new", "new"] {
            h.remember(t)
        }
        for (up, before, after) in [
            (true, "draft", "new"),
            (true, "new", "old"),
            (true, "old", "old"),
            (false, "old", "new"),
            (false, "new", "draft"),
            (true, "draft", "new"),
            (true, "edited", "new"),
            (false, "new", "edited"),
        ] {
            assert_eq!(h.recall(up, before.into()).as_deref(), Some(after))
        }
    }
    #[test]
    fn bounded_and_single_line() {
        let mut h = History::default();
        for n in 0..100 {
            h.remember(&n.to_string())
        }
        h.remember("a\r\nb");
        h.remember(&"x".repeat(901));
        assert_eq!(h.entries.len(), 50);
        assert_eq!(h.entries[0], "a b");
    }
}
