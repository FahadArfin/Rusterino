//! In-window settings browser. The chat workers continue to receive messages.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub(super) const DEFAULT_LIMIT: usize = 350;
const LIMITS: [usize; 5] = [100, 200, DEFAULT_LIMIT, 500, 1000];
const FONTS: [&str; 4] = ["Segoe UI", "Calibri", "Arial", "Consolas"];
const THEMES: [&str; 4] = ["Charcoal", "Midnight", "Graphite", "Black"];
const DENSITY: [&str; 3] = ["Compact", "Normal", "Roomy"];

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub(super) struct Prefs {
    theme: usize,
    family: usize,
    density: usize,
    pub limit: usize,
    pub wheel: i32,
    pub badges: bool,
    pub highlights: bool,
    pub suggestions: bool,
    pub emotes: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: 0,
            family: 0,
            density: 1,
            limit: DEFAULT_LIMIT,
            wheel: 3,
            badges: true,
            highlights: true,
            suggestions: true,
            emotes: true,
        }
    }
}
impl Prefs {
    pub fn load() -> Self {
        Self::from_path(&auth::dir().join("preferences.json"))
    }
    fn from_path(path: &Path) -> Self {
        let mut p: Self = fs::read(path)
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        if !LIMITS.contains(&p.limit) {
            p.limit = DEFAULT_LIMIT
        }
        p.theme = p.theme.min(THEMES.len() - 1);
        p.family = p.family.min(FONTS.len() - 1);
        p.density = p.density.min(DENSITY.len() - 1);
        p.wheel = p.wheel.clamp(1, 10);
        p
    }
    fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, path)
    }
    pub fn background(&self) -> u32 {
        [BG, 0x101827, 0x202125, 0x000000][self.theme]
    }
    pub fn spacing(&self) -> i32 {
        [5, 9, 15][self.density]
    }
    pub fn font(&self) -> &'static str {
        FONTS[self.family]
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    Appearance,
    Chat,
    Buffers,
    Accounts,
    Application,
}
use Page::*;
const PAGES: [Page; 5] = [Appearance, Chat, Buffers, Accounts, Application];
impl Page {
    fn name(self) -> &'static str {
        match self {
            Appearance => "Appearance",
            Chat => "Messages",
            Buffers => "Buffers",
            Accounts => "Accounts",
            Application => "Application",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Theme,
    Font,
    Zoom,
    Spacing,
    Badges,
    Highlights,
    Emotes,
    Suggestions,
    Pause,
    Hover,
    HistorySize,
    Wheel,
    LoginTo(usize),
    Api,
    Reconnect,
    Updates,
}
use Item::*;
const ITEMS: &[(Page, Item, &str, &str)] = &[
    (
        Appearance,
        Theme,
        "Chat background",
        "Choose a dark theme for the timeline",
    ),
    (
        Appearance,
        Font,
        "Chat font",
        "Typeface for names and messages",
    ),
    (
        Appearance,
        Zoom,
        "Text size",
        "Zoom with Ctrl and the mouse wheel",
    ),
    (
        Appearance,
        Spacing,
        "Line spacing",
        "Space between lines of chat",
    ),
    (
        Appearance,
        Badges,
        "User badges",
        "Show role, subscriber and community badges",
    ),
    (
        Chat,
        Highlights,
        "Highlight mentions",
        "Mark messages addressed to you in blue",
    ),
    (
        Chat,
        Emotes,
        "Show emotes",
        "Display images instead of emote names",
    ),
    (
        Chat,
        Suggestions,
        "Live suggestions",
        "Use Tab to complete trending emotes",
    ),
    (
        Chat,
        Pause,
        "Adaptive pause",
        "Brief reading breaks during bursts",
    ),
    (
        Chat,
        Hover,
        "Pause on hover",
        "Hold chat while the pointer rests on it",
    ),
    (
        Buffers,
        HistorySize,
        "Chat history",
        "Messages per source and paused buffer",
    ),
    (
        Buffers,
        Wheel,
        "Scroll speed",
        "Messages per mouse wheel step",
    ),
    (
        Accounts,
        LoginTo(0),
        "Twitch",
        "Sign in through your browser",
    ),
    (Accounts, LoginTo(1), "Kick", "Sign in through your browser"),
    (
        Accounts,
        LoginTo(2),
        "YouTube",
        "Sign in through your browser",
    ),
    (Accounts, Api, "API settings", "Edit provider configuration"),
    (
        Application,
        Reconnect,
        "Reconnect",
        "Restart the current channel connection",
    ),
    (Application, Updates, "Check for updates", "Windows desktop"),
];
const TOP: i32 = 136;
const ROW: i32 = 64;
const FOOT: i32 = 52;
fn left(w: i32) -> i32 {
    if w < 600 { 148 } else { 174 }
}
fn results(page: Page, q: &str) -> Vec<usize> {
    let q = q.trim().to_lowercase();
    ITEMS
        .iter()
        .enumerate()
        .filter_map(|(i, (p, _, name, detail))| {
            let matched = if q.is_empty() {
                *p == page
            } else {
                let hay = format!("{} {name} {detail}", p.name()).to_lowercase();
                q.split_whitespace().all(|word| hay.contains(word))
            };
            matched.then_some(i)
        })
        .collect()
}
pub(super) struct Panel {
    pub open: bool,
    find: HWND,
    page: Page,
    query: String,
    scroll: i32,
    focus: Option<usize>,
    failed: bool,
}
impl Panel {
    pub fn new(find: HWND) -> Self {
        Self {
            open: false,
            find,
            page: Appearance,
            query: String::new(),
            scroll: 0,
            focus: None,
            failed: false,
        }
    }
    pub unsafe fn resize(&self, w: i32) {
        MoveWindow(
            self.find,
            left(w) + 50,
            55,
            (w - left(w) - 104).max(32),
            23,
            1,
        );
    }
    unsafe fn rows(&mut self) -> Vec<usize> {
        let query = read(self.find);
        if self.query != query {
            self.query = query;
            self.scroll = 0;
            self.focus = None;
        }
        results(self.page, &self.query)
    }
    fn max_scroll(&self, count: usize, h: i32) -> i32 {
        let extra = match self.page {
            _ if !self.query.trim().is_empty() => 0,
            Appearance => 178,
            Buffers => 68,
            _ => 0,
        };
        (count as i32 * ROW + extra - (h - FOOT - TOP)).max(0)
    }
}

enum Control {
    Toggle(bool),
    Choice(String),
    Button(&'static str),
}
use Control::*;
impl App {
    pub(super) unsafe fn open_panel(&mut self, page: Page) {
        self.card = None;
        self.close_picker();
        self.panel.open = true;
        self.panel.page = page;
        self.panel.scroll = 0;
        self.panel.focus = None;
        self.animating = false;
        self.pointer = None;
        self.message_buttons.clear();
        ShowWindow(self.input, SW_HIDE);
        ShowWindow(self.channel, SW_HIDE);
        set(self.panel.find, "");
        ShowWindow(self.panel.find, SW_SHOW);
        SetFocus(self.panel.find);
        self.update();
    }
    pub(super) unsafe fn close_panel(&mut self) {
        self.panel.open = false;
        self.pointer = None;
        ShowWindow(self.panel.find, SW_HIDE);
        ShowWindow(self.input, SW_SHOW);
        if self.joining {
            ShowWindow(self.channel, SW_SHOW);
        }
        SetFocus(if self.joining {
            self.channel
        } else {
            self.input
        });
        self.update();
    }
    fn control(&self, key: Item) -> Control {
        let p = &self.prefs;
        match key {
            Theme => Choice(THEMES[p.theme].into()),
            Font => Choice(p.font().into()),
            Zoom => Choice(format!("{} px", self.size)),
            Spacing => Choice(DENSITY[p.density].into()),
            Badges => Toggle(p.badges),
            Highlights => Toggle(p.highlights),
            Emotes => Toggle(p.emotes),
            Suggestions => Toggle(p.suggestions),
            Pause => Choice(format!("{:?}", self.pacing.mode)),
            Hover => Toggle(self.pacing.hover),
            HistorySize => Choice(p.limit.to_string()),
            Wheel => Choice(p.wheel.to_string()),
            LoginTo(i) => Button(if self.refreshing[i] {
                "Restoring"
            } else if self.logins[i].token.is_empty() {
                "Sign in"
            } else {
                "Sign out"
            }),
            Api => Button("Open"),
            Reconnect => Button("Reconnect"),
            Updates => Button("Check now"),
        }
    }
    unsafe fn change(&mut self, key: Item, d: i32) {
        let cycle = |i: usize, n: usize| (i as i32 + d).rem_euclid(n as i32) as usize;
        let p = &mut self.prefs;
        match key {
            Theme => p.theme = cycle(p.theme, THEMES.len()),
            Font => {
                p.family = cycle(p.family, FONTS.len());
                self.zoom(self.size);
            }
            Zoom => self.zoom(self.size + d),
            Spacing => p.density = cycle(p.density, DENSITY.len()),
            Badges => p.badges = !p.badges,
            Highlights => p.highlights = !p.highlights,
            Emotes => p.emotes = !p.emotes,
            Suggestions => {
                p.suggestions = !p.suggestions;
                offer(self.input, None);
            }
            Pause => {
                let modes = pacing::MODES;
                let i = modes.iter().position(|m| *m == self.pacing.mode).unwrap();
                self.pacing.mode = modes[cycle(i, modes.len())];
            }
            Hover => self.pacing.hover = !self.pacing.hover,
            Wheel => p.wheel = (p.wheel + d).clamp(1, 10),
            HistorySize => {
                let i = LIMITS.iter().position(|n| *n == p.limit).unwrap();
                p.limit = LIMITS[(i as i32 + d).clamp(0, LIMITS.len() as i32 - 1) as usize];
                for room in &mut self.rooms {
                    room.set_limit(p.limit);
                }
            }
            LoginTo(_) | Api | Reconnect | Updates => {
                if let LoginTo(i) = key
                    && !self.logins[i].token.is_empty()
                {
                    let prompt = format!("Sign out of {:?}?", SITES[i]);
                    if MessageBoxW(
                        self.hw,
                        wide(&prompt).as_ptr(),
                        wide("Rusterino").as_ptr(),
                        MB_YESNO | MB_DEFBUTTON2,
                    ) != IDYES
                    {
                        return;
                    }
                }
                self.close_panel();
                match key {
                    LoginTo(i) => self.toggle_account(i),
                    Api => {
                        auth::settings();
                        self.say("Save providers.json, then sign in or reconnect");
                    }
                    Reconnect => {
                        if let Some(room) = self.rooms.get_mut(self.active) {
                            room.reconnect(self.logins[room.site as usize].clone());
                            self.notice.clear();
                        } else {
                            self.say("Join a channel first");
                        }
                    }
                    Updates => self.check(true),
                    _ => unreachable!(),
                }
                return;
            }
        }
        if matches!(key, Pause | Hover) {
            self.panel.failed = !self.apply_pacing();
        } else if !self.testing {
            self.panel.failed = if key == Zoom {
                !self.normal_launch || self.save_workspace().is_err()
            } else {
                self.prefs
                    .save(&auth::dir().join("preferences.json"))
                    .is_err()
            };
        }
        self.update();
    }
    pub(super) unsafe fn panel_scroll(&mut self, delta: i32) {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        let count = self.panel.rows().len();
        self.panel.scroll =
            (self.panel.scroll + delta).clamp(0, self.panel.max_scroll(count, r.bottom));
        self.update()
    }
    pub(super) unsafe fn panel_key(&mut self, k: u32, ctrl: bool) -> bool {
        let find = self.panel.find;
        if ctrl && k == 9 {
            let i = PAGES.iter().position(|p| *p == self.panel.page).unwrap();
            let step = if GetKeyState(16) < 0 {
                PAGES.len() - 1
            } else {
                1
            };
            self.open_panel(PAGES[(i + step) % PAGES.len()]);
            return true;
        }
        if ctrl && k == 70 {
            SetFocus(find);
            SendMessageW(find, 0xb1, 0, -1);
            return true;
        }
        if ctrl && GetFocus() == find && completion::shortcut(find, k) {
            return true;
        }
        let rows = self.panel.rows();
        match k {
            27 => {
                if !self.panel.query.is_empty() {
                    set(find, "");
                } else {
                    self.close_panel();
                }
            }
            9 | 38 | 40 if !rows.is_empty() => {
                let up = k == 38 || (k == 9 && GetKeyState(16) < 0);
                let n = rows.len();
                let i = match self.panel.focus {
                    None if up => n - 1,
                    None => 0,
                    Some(i) if up => (i + n - 1) % n,
                    Some(i) => (i + 1) % n,
                };
                self.panel.focus = Some(i);
                SetFocus(self.hw);
                let mut r = RECT::default();
                GetClientRect(self.hw, &mut r);
                let y = i as i32 * ROW;
                self.panel.scroll = self
                    .panel
                    .scroll
                    .min(y)
                    .max(y + ROW - (r.bottom - FOOT - TOP))
                    .max(0);
            }
            37 | 39 | 13 | 32 if self.panel.focus.is_some() => {
                if let Some(&i) = rows.get(self.panel.focus.unwrap()) {
                    let key = ITEMS[i].1;
                    if k == 13 || k == 32 || matches!(self.control(key), Choice(_)) {
                        self.change(key, if k == 37 { -1 } else { 1 });
                    }
                }
            }
            13 if !rows.is_empty() => {
                self.panel.focus = Some(0);
                self.panel.scroll = 0;
                SetFocus(self.hw);
            }
            33 | 34 => self.panel_scroll(if k == 33 { -ROW * 3 } else { ROW * 3 }),
            _ => return false,
        }
        self.update();
        true
    }
    pub(super) unsafe fn panel_click(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let side = left(w);
        if x >= side && y >= h - FOOT {
            if x >= w - 106 {
                self.close_panel();
            }
            return;
        }
        if y < 94 {
            if x > side {
                if x > w - 50 {
                    set(self.panel.find, "");
                }
                SetFocus(self.panel.find);
                self.panel.focus = None;
                self.update();
            }
            return;
        }
        if x < side {
            if let Some(&page) = PAGES.get(((y - 94) / 38) as usize) {
                self.open_panel(page);
            }
            return;
        }
        let rows = self.panel.rows();
        if y < TOP {
            return;
        }
        let i = ((y - TOP + self.panel.scroll) / ROW) as usize;
        if x >= w - 14 {
            let max = self.panel.max_scroll(rows.len(), h);
            let track = (h - FOOT - TOP).max(1);
            self.panel.scroll = ((y - TOP) * (track + max) / track - track / 2).clamp(0, max);
            self.update();
            return;
        }
        if x < side + 16 || (y - TOP + self.panel.scroll) % ROW >= ROW - 5 {
            return;
        }
        if let Some(&idx) = rows.get(i) {
            let key = ITEMS[idx].1;
            self.panel.focus = Some(i);
            SetFocus(self.hw);
            let right = w - 29;
            match self.control(key) {
                Toggle(_) => self.change(key, 1),
                Button(_) if (right - 104..right).contains(&x) => self.change(key, 1),
                Choice(_) if (right - 136..right).contains(&x) => {
                    self.change(key, if x < right - 104 { -1 } else { 1 })
                }
                _ => self.update(),
            }
        }
    }
}
impl Room {
    fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        for buf in [&mut self.lines, &mut self.held] {
            buf.drain(..buf.len().saturating_sub(limit));
            buf.shrink_to_fit();
        }
        for source in &mut self.linked {
            source.set_limit(limit);
        }
        self.advance_scroll(self.visible_len(), Instant::now());
    }
}
impl App {
    pub(super) unsafe fn paint_panel(&mut self, dc: HDC, w: i32, h: i32) {
        let side = left(w);
        let rows = self.panel.rows();
        let query = !self.panel.query.trim().is_empty();
        let max = self.panel.max_scroll(rows.len(), h);
        self.panel.scroll = self.panel.scroll.min(max);
        let small = font(14, false);
        let old = SelectObject(dc, self.title_font);
        let orange = 0xff995c;
        let muted = 0xa4a5b1;
        let right = w - 29;
        rect(dc, 0, 32, w, h - 32, 0x101013);
        rect(dc, 0, 32, side, h - 32, 0x17171b);
        rect(dc, side, 32, 1, h - 32, 0x29292f);
        label(dc, 20, 44, side - 26, 42, "Settings", WHITE, false);
        round(dc, side + 14, 46, w - side - 30, 39, 10, FIELD, 0x414149);
        glyph::search(dc, side + 34, 65, 9, muted);
        if query {
            glyph::close(dc, w - 35, 65, 7, muted);
        }
        SelectObject(dc, self.small);
        for (i, page) in PAGES.into_iter().enumerate() {
            let y = 94 + i as i32 * 38;
            let active = self.panel.page == page && !query;
            let tint = if active { orange } else { 0xb9bbc6 };
            let hot = self
                .pointer
                .is_some_and(|(px, py)| px < side && (y..y + 35).contains(&py));
            if active || hot {
                let color = if active { 0x36261f } else { 0x24242a };
                round(dc, 8, y, side - 16, 35, 8, color, color);
            }
            let draw = match page {
                Appearance => glyph::eye,
                Chat => glyph::smile,
                Buffers => glyph::signal,
                Accounts => glyph::user,
                Application => glyph::logo,
            };
            draw(dc, 25, y + 17, 9, tint);
            label(dc, 40, y, side - 46, 35, page.name(), tint, false);
        }
        let x = side + 16;
        SelectObject(dc, self.title_font);
        label(
            dc,
            x + 2,
            93,
            w - x - 22,
            36,
            if query {
                "Search results"
            } else {
                self.panel.page.name()
            },
            WHITE,
            false,
        );
        let saved = SaveDC(dc);
        IntersectClipRect(dc, side + 1, TOP, w, h - FOOT);
        if rows.is_empty() {
            SelectObject(dc, self.body_font);
            label(
                dc,
                x,
                TOP,
                w - x - 14,
                60,
                "No matches. Try font, pause or history.",
                muted,
                true,
            );
        }
        for (i, &index) in rows.iter().enumerate() {
            let y = TOP + i as i32 * ROW - self.panel.scroll;
            if y + ROW <= TOP || y >= h - FOOT {
                continue;
            }
            let (_, key, title, hint) = ITEMS[index];
            let hot = self.pointer.is_some_and(|(px, py)| {
                (x..w - 16).contains(&px) && (y..y + ROW - 5).contains(&py)
            });
            let focused = self.panel.focus == Some(i) && GetFocus() != self.panel.find;
            if focused || hot {
                rect(
                    dc,
                    x + 3,
                    y + 10,
                    2,
                    ROW - 25,
                    if focused { ACCENT } else { 0x57575f },
                );
            }
            let action = self.control(key);
            let len = match action {
                Choice(_) => 136,
                Button(_) => 104,
                Toggle(_) => 40,
            };
            let mut tx = x + 14;
            if let LoginTo(idx) = key {
                glyph::platform(dc, tx + 9, y + 29, 9, SITES[idx]);
                tx += 27;
            }
            let tw = right - len - tx - 6;
            SelectObject(dc, self.small);
            let compact = tw < 190 && !matches!(key, LoginTo(_));
            label(
                dc,
                tx,
                y + if compact { 0 } else { 7 },
                tw,
                if compact { 58 } else { 22 },
                title,
                WHITE,
                false,
            );
            SelectObject(dc, small);
            let detail = match key {
                LoginTo(idx) if !self.logins[idx].name.is_empty() => {
                    format!("Signed in as {}", self.logins[idx].name)
                }
                Updates => format!("Rusterino v0.2.{}", crate::update::build()),
                Pause => match self.pacing.mode {
                    pacing::Mode::Off => "Continuous scrolling".into(),
                    pacing::Mode::Light => "Reading breaks up to 1 second".into(),
                    pacing::Mode::Balanced => "Reading breaks up to 2 seconds".into(),
                    pacing::Mode::Relaxed => "Reading breaks up to 2.5 seconds".into(),
                },
                _ => hint.to_string(),
            };
            if !compact {
                label(dc, tx, y + 29, tw, 22, &detail, muted, false);
            }
            match action {
                Toggle(on) => {
                    let color = if on { ACCENT } else { 0x464650 };
                    round(dc, right - 40, y + 18, 40, 22, 11, color, color);
                    let dot = if on { 0x22160e } else { WHITE };
                    round(
                        dc,
                        right - if on { 19 } else { 37 },
                        y + 21,
                        16,
                        16,
                        8,
                        dot,
                        dot,
                    );
                }
                Choice(value) => {
                    round(dc, right - 136, y + 13, 136, 33, 8, 0x28282f, 0x414149);
                    label(dc, right - 109, y + 13, 82, 33, &value, WHITE, true);
                    SelectObject(dc, self.title_font);
                    label(dc, right - 136, y + 11, 28, 33, "‹", orange, true);
                    label(dc, right - 28, y + 11, 28, 33, "›", orange, true);
                }
                Button(text) => {
                    round(dc, right - 104, y + 13, 104, 33, 8, 0x2c2c34, 0x43434a);
                    SelectObject(dc, self.small);
                    label(dc, right - 104, y + 13, 104, 33, text, WHITE, true);
                }
            }
        }
        if !query && self.panel.page == Appearance {
            let y = TOP + rows.len() as i32 * ROW + 12 - self.panel.scroll;
            SelectObject(dc, self.small);
            label(dc, x + 2, y, w - x - 20, 24, "Preview", muted, false);
            let line = self.size + self.prefs.spacing() + 6;
            round(
                dc,
                x,
                y + 34,
                w - x - 16,
                2 * line + 14,
                10,
                self.prefs.background(),
                0x323239,
            );
            let tx = x + 14 + if self.prefs.badges { self.size + 4 } else { 0 };
            for (i, name, text, color) in [
                (0, "Luna:", "What a play!", 0x76dafc),
                (1, "Kai:", "One more round?", 0xf1a2d0),
            ] {
                let top = y + 41 + i * line;
                if i == 0 && self.prefs.badges {
                    glyph::star(
                        dc,
                        x + 14 + self.size / 2,
                        top + line / 2,
                        self.size * 2 / 5,
                        0xd09cff,
                        true,
                    );
                }
                SelectObject(dc, self.bold);
                let mut size = SIZE::default();
                GetTextExtentPoint32W(dc, wide(name).as_ptr(), name.len() as i32, &mut size);
                label(dc, tx, top, size.cx + 3, line, name, color, false);
                let start = tx + size.cx + self.size / 3;
                SelectObject(dc, self.normal);
                label(dc, start, top, w - start - 26, line, text, WHITE, false);
            }
        }
        if !query && self.panel.page == Buffers {
            SelectObject(dc, small);
            let y = TOP + 2 * ROW + 10 - self.panel.scroll;
            label(
                dc,
                x + 2,
                y,
                w - x - 20,
                21,
                "Larger buffers use more RAM.",
                orange,
                false,
            );
            label(
                dc,
                x + 2,
                y + 21,
                w - x - 20,
                21,
                "Smaller buffers discard older messages.",
                muted,
                false,
            );
        }
        RestoreDC(dc, saved);
        if max > 0 {
            let track = h - FOOT - TOP;
            let thumb = (track * track / (track + max)).max(12);
            round(
                dc,
                w - 10,
                TOP + (track - thumb) * self.panel.scroll / max,
                4,
                thumb,
                2,
                0x676772,
                0x676772,
            );
        }
        rect(dc, side + 1, h - FOOT, w - side, 1, 0x29292f);
        SelectObject(dc, small);
        if h >= 360 {
            label(
                dc,
                18,
                h - FOOT,
                side - 20,
                FOOT,
                &format!("v0.2.{}", crate::update::build()),
                muted,
                false,
            );
        }
        label(
            dc,
            x,
            h - FOOT,
            w - x - 115,
            FOOT,
            if self.panel.failed {
                "Could not save changes"
            } else {
                "Changes save automatically"
            },
            if self.panel.failed { orange } else { muted },
            false,
        );
        round(dc, w - 103, h - 42, 87, 32, 8, ACCENT, ACCENT);
        SelectObject(dc, self.small);
        label(dc, w - 103, h - 42, 87, 32, "Done", 0x20150e, true);
        SelectObject(dc, old);
        DeleteObject(small);
    }
}
pub(super) unsafe fn check(a: &mut App) {
    set(a.input, "keep draft");
    a.click(a.width() - 166, 15);
    assert!(a.panel.open);
    let previous = a.size;
    let dc = GetDC(a.hw);
    a.paint(dc, 740, 800);
    a.panel_click(740 - 42, TOP + ROW * 2 + 25, 740, 800);
    assert!(a.panel.open);
    assert_eq!(a.size, (previous + 1).min(36));
    a.open_panel(Buffers);
    a.panel_click(740 - 155, TOP + 25, 740, 800);
    assert_eq!(a.prefs.limit, 200);
    assert!(
        a.rooms
            .iter()
            .flat_map(|r| r.sources())
            .all(|r| r.limit == 200)
    );
    a.paint(dc, 480, 320);
    set(a.panel.find, "twitch");
    assert_eq!(a.panel.rows().len(), 1);
    a.panel_key(27, false);
    assert!(a.panel.open);
    a.panel_key(27, false);
    assert!(!a.panel.open);
    assert_eq!(read(a.input), "keep draft");
    ReleaseDC(a.hw, dc);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_cover_live_paused_and_combined_chat() {
        let room = || {
            Room::with_channels(
                Site::Twitch,
                "sample".into(),
                sync_channel(1).0,
                sync_channel(1).1,
            )
        };
        let mut r = room();
        r.linked.push(room());
        r.combined = true;
        for source in std::iter::once(&mut r.lines).chain(r.linked.iter_mut().map(|s| &mut s.lines))
        {
            for i in 0..320 {
                source.push_back(Line {
                    seq: i,
                    ..Default::default()
                });
            }
        }
        r.set_limit(500);
        assert_eq!(r.visible().len(), 500);
        r.scroll_by(4, Instant::now());
        for i in 320..570 {
            r.lines.push_back(Line {
                seq: i,
                ..Default::default()
            });
        }
        r.set_limit(100);
        assert_eq!(r.visible().len(), 200);
        assert_eq!(r.visible_len(), 200);
        r.live();
        assert_eq!(r.visible_len(), 100);
        assert_eq!(r.lines.front().unwrap().seq, 470);
    }
    #[test]
    fn search_across_categories() {
        assert_eq!(results(Accounts, "  ZoOM "), vec![2]);
        assert_eq!(results(Chat, "buffers history"), vec![10]);
        assert!(results(Accounts, "unrelated").is_empty());
    }
    #[test]
    fn settings_round_trip_and_bounds() {
        let file =
            std::env::temp_dir().join(format!("rusterino-prefs-{}.json", std::process::id()));
        let p = Prefs {
            family: 2,
            limit: 500,
            emotes: false,
            ..Default::default()
        };
        p.save(&file).unwrap();
        assert_eq!(Prefs::from_path(&file), p);
        fs::write(&file, br#"{"wheel":-30,"family":900,"limit":99999}"#).unwrap();
        let p = Prefs::from_path(&file);
        assert_eq!((p.wheel, p.font(), p.limit), (1, "Consolas", DEFAULT_LIMIT));
        fs::remove_file(file).unwrap();
    }
}
