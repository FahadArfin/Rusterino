//! In-window settings browser. The chat workers continue to receive messages.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Serialize, Deserialize)]
pub(super) struct LastCheck {
    at: u64,
    failed: bool,
}
impl LastCheck {
    pub(super) fn load() -> Option<Self> {
        serde_json::from_slice(&fs::read(auth::dir().join("last-update-check.json")).ok()?).ok()
    }
    pub(super) fn record(failed: bool, testing: bool) -> Self {
        let stamp = Self {
            at: auth::now(),
            failed,
        };
        if !testing && let Ok(bytes) = serde_json::to_vec(&stamp) {
            let _ = fs::write(auth::dir().join("last-update-check.json"), bytes);
        }
        stamp
    }
}

fn local_time(seconds: u64) -> Option<SYSTEMTIME> {
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = seconds
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        (FileTimeToSystemTime(&ft, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) != 0)
            .then_some(local)
    }
}

fn check_time(seconds: u64, today: &SYSTEMTIME) -> String {
    let Some(t) = local_time(seconds) else {
        return "Unavailable".into();
    };
    let date = if (t.wYear, t.wMonth, t.wDay) == (today.wYear, today.wMonth, today.wDay) {
        "Today".into()
    } else {
        format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
    };
    format!(
        "{date}  {}:{:02} {}",
        (t.wHour + 11) % 12 + 1,
        t.wMinute,
        if t.wHour < 12 { "AM" } else { "PM" }
    )
}

impl App {
    fn update_times(&self, now: Instant, wall: std::time::SystemTime) -> (String, String) {
        let epoch = std::time::UNIX_EPOCH;
        let seconds = wall.duration_since(epoch).unwrap_or_default().as_secs();
        let today = local_time(seconds).unwrap_or_default();
        let last = match &self.last_check {
            None => "Never".into(),
            Some(check) => check_time(check.at, &today),
        };
        let next = match self.next_check {
            Some(due) if due <= now => "Due now".into(),
            Some(due) => check_time(
                (wall + (due - now))
                    .duration_since(epoch)
                    .unwrap_or_default()
                    .as_secs(),
                &today,
            ),
            None if self.prefs.update_checks == Schedule::Startup => "Next launch".into(),
            None => "Manual only".into(),
        };
        (last, next)
    }
}

pub(super) const DEFAULT_LIMIT: usize = 350;
const LIMITS: [usize; 5] = [100, 200, DEFAULT_LIMIT, 500, 1000];
// Zero selects automatic sizing. Fixed values are heights in pixels.
const EMOTE_HEIGHTS: [i32; 10] = [0, 20, 24, 28, 32, 40, 48, 56, 64, 80];
const BADGE_SIZES: [i32; 10] = [0, 12, 16, 18, 20, 24, 28, 32, 40, 48];
const FONTS: [&str; 4] = ["Segoe UI", "Calibri", "Arial", "Consolas"];
const THEMES: [&str; 4] = ["Charcoal", "Midnight", "Graphite", "Black"];
const DENSITY: [&str; 3] = ["Compact", "Normal", "Roomy"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
enum Schedule {
    Every(u16),
    Startup,
    Manual,
}

const SUGGESTION_SECONDS: &[u64] = &[1, 2, 3, 5, 10];
const DEFAULT_SECONDS: u64 = 2;
const DEFAULT_CHECK: Schedule = Schedule::Every(15);
const CHECKS: &[(Schedule, &str)] = &[
    (Schedule::Every(5), "5 minutes"),
    (DEFAULT_CHECK, "15 minutes"),
    (Schedule::Every(30), "30 minutes"),
    (Schedule::Every(60), "1 hour"),
    (Schedule::Every(240), "4 hours"),
    (Schedule::Every(1440), "24 hours"),
    (Schedule::Startup, "Startup only"),
    (Schedule::Manual, "Manual only"),
];

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub(super) struct Prefs {
    update_checks: Schedule,
    theme: usize,
    family: usize,
    density: usize,
    emote_px: i32,
    badge_px: i32,
    pub limit: usize,
    pub wheel: i32,
    pub badges: bool,
    pub highlights: bool,
    pub suggestions: bool,
    suggestion_seconds: u64,
    pub reasons: Vec<String>,
    pub durations: Vec<String>,
    pub emotes: bool,
}
fn default_reasons() -> Vec<String> {
    [
        "Spam",
        "Harassment",
        "Spoilers",
        "Hate speech",
        "Backseating",
        "Self-promotion",
        "Off-topic messages",
    ]
    .map(String::from)
    .into()
}

fn reason_lines(text: &str) -> Option<Vec<String>> {
    let mut reasons = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in text.lines() {
        let reason = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if reason.chars().count() > 500 || reason.chars().any(char::is_control) {
            return None;
        }
        if !reason.is_empty() && seen.insert(reason.to_lowercase()) {
            reasons.push(reason);
        }
    }
    (reasons.join("\r\n").encode_utf16().count() <= 900).then_some(reasons)
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            update_checks: DEFAULT_CHECK,
            theme: 0,
            family: 0,
            density: 1,
            emote_px: 0,
            badge_px: 0,
            limit: DEFAULT_LIMIT,
            wheel: 3,
            badges: true,
            highlights: true,
            suggestions: true,
            suggestion_seconds: DEFAULT_SECONDS,
            reasons: default_reasons(),
            durations: commands::default_durations(),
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
        if !CHECKS.iter().any(|&(value, _)| value == p.update_checks) {
            p.update_checks = DEFAULT_CHECK;
        }
        if !SUGGESTION_SECONDS.contains(&p.suggestion_seconds) {
            p.suggestion_seconds = DEFAULT_SECONDS;
        }
        if !LIMITS.contains(&p.limit) {
            p.limit = DEFAULT_LIMIT
        }
        if !EMOTE_HEIGHTS.contains(&p.emote_px) {
            p.emote_px = 0;
        }
        if !BADGE_SIZES.contains(&p.badge_px) {
            p.badge_px = 0;
        }
        p.reasons = reason_lines(&p.reasons.join("\r\n")).unwrap_or_else(default_reasons);
        p.durations = commands::duration_lines(&p.durations.join("\r\n"))
            .ok()
            .filter(|v| v.join("\r\n").len() <= 900)
            .unwrap_or_else(commands::default_durations);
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
    pub(super) fn suggestion_hold(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.suggestion_seconds)
    }
    pub(super) fn next_update_check(&self, now: Instant, startup: bool) -> Option<Instant> {
        match self.update_checks {
            Schedule::Manual => None,
            _ if startup => Some(now),
            Schedule::Startup => None,
            Schedule::Every(minutes) => {
                Some(now + std::time::Duration::from_secs(u64::from(minutes) * 60))
            }
        }
    }
    pub fn background(&self) -> u32 {
        [BG, 0x101827, 0x202125, 0x000000][self.theme]
    }
    pub fn badge_size(&self, text_size: i32) -> i32 {
        if self.badge_px == 0 {
            (text_size + 4).clamp(22, 36)
        } else {
            self.badge_px
        }
    }
    pub fn emote_height(&self, text_size: i32) -> i32 {
        if self.emote_px == 0 {
            (text_size * 2).max(40)
        } else {
            self.emote_px
        }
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
    EmoteSize,
    BadgeSize,
    Spacing,
    Badges,
    Highlights,
    Emotes,
    Suggestions,
    SuggestionHold,
    Pause,
    Hover,
    HistorySize,
    Wheel,
    LoginTo(usize),
    Moderation,
    Reasons,
    Durations,
    Api,
    Reconnect,
    InstallUpdate,
    Updates,
    UpdateFrequency,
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
        EmoteSize,
        "Emote size",
        "Auto scales with text from 40 to 72 px.",
    ),
    (
        Appearance,
        BadgeSize,
        "Badge size",
        "Auto scales with text from 22 to 36 px.",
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
        SuggestionHold,
        "Autocomplete hold",
        "Time before a live suggestion fades out",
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
    (
        Accounts,
        Moderation,
        "Twitch moderation",
        "Optional sign-in for bans and timeouts",
    ),
    (
        Chat,
        Reasons,
        "Moderation reasons",
        "Edit ban and timeout suggestions",
    ),
    (
        Chat,
        Durations,
        "Timeout durations",
        "Edit timeout length suggestions",
    ),
    (Accounts, Api, "API settings", "Edit provider configuration"),
    (
        Application,
        Reconnect,
        "Reconnect",
        "Restart the current channel connection",
    ),
    (
        Application,
        InstallUpdate,
        "Update status",
        "Check for updates and install the latest version",
    ),
    (Application, Updates, "Check for updates", ""),
    (
        Application,
        UpdateFrequency,
        "Update checks",
        "How often to check for updates automatically",
    ),
];
const TOP: i32 = 136;
const ROW: i32 = 64;
fn row_height(key: Item) -> i32 {
    if key == Updates { ROW + 48 } else { ROW }
}
fn row_offset(rows: &[usize], index: usize) -> i32 {
    rows[..index].iter().map(|&i| row_height(ITEMS[i].1)).sum()
}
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
impl Item {
    fn count(self) -> usize {
        match self {
            Theme => THEMES.len(),
            Font => FONTS.len(),
            Zoom => 27,
            EmoteSize => EMOTE_HEIGHTS.len(),
            BadgeSize => BADGE_SIZES.len(),
            Spacing => DENSITY.len(),
            SuggestionHold => SUGGESTION_SECONDS.len(),
            Pause => pacing::MODES.len(),
            HistorySize => LIMITS.len(),
            UpdateFrequency => CHECKS.len(),
            Wheel => 10,
            _ => 0,
        }
    }
    fn option(self, i: usize) -> String {
        match self {
            Theme => THEMES[i].into(),
            Font => FONTS[i].into(),
            EmoteSize | BadgeSize if i == 0 => "Auto".into(),
            BadgeSize => format!("{} px", BADGE_SIZES[i]),
            EmoteSize => format!("{} px", EMOTE_HEIGHTS[i]),
            Zoom => format!("{} px", 10 + i),
            Spacing => DENSITY[i].into(),
            SuggestionHold => match SUGGESTION_SECONDS[i] {
                1 => "1 second".into(),
                seconds => format!("{seconds} seconds"),
            },
            Pause => format!("{:?}", pacing::MODES[i]),
            HistorySize => LIMITS[i].to_string(),
            UpdateFrequency => CHECKS[i].1.into(),
            Wheel => (i + 1).to_string(),
            _ => unreachable!(),
        }
    }
}
const OPTION_HEIGHT: i32 = 28;
const SELECT_WIDTH: i32 = 136;

struct Dropdown {
    key: Item,
    selected: usize,
    cursor: usize,
    first: usize,
    visible: usize,
    x: i32,
    y: i32,
    window: (i32, i32),
}
impl Dropdown {
    fn new(key: Item, selected: usize, row_y: i32, w: i32, h: i32) -> Self {
        // Prefer opening below the field. Stay clear of the native search edit.
        let below = h - row_y - 60;
        let above = row_y + 13 - 102;
        let page = key.count().min(10);
        let down = below >= above || below >= page as i32 * OPTION_HEIGHT;
        let room = if down { below } else { above };
        let visible = page.min((room / OPTION_HEIGHT).max(1) as usize);
        let y = if down {
            row_y + 50
        } else {
            row_y + 9 - visible as i32 * OPTION_HEIGHT - 8
        };
        let first = selected
            .saturating_sub(visible / 2)
            .min(key.count() - visible);
        Self {
            key,
            selected,
            cursor: selected,
            first,
            visible,
            x: w - 29 - SELECT_WIDTH,
            y,
            window: (w, h),
        }
    }
    fn height(&self) -> i32 {
        self.visible as i32 * OPTION_HEIGHT
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if (self.x..self.x + SELECT_WIDTH).contains(&x)
            && (self.y + 4..self.y + 4 + self.height()).contains(&y)
        {
            Some(self.first + ((y - self.y - 4) / OPTION_HEIGHT) as usize)
        } else {
            None
        }
    }
    fn navigate(&mut self, k: u32) {
        let last = self.key.count() - 1;
        self.cursor = match k {
            36 => 0,
            35 => last,
            38 => self.cursor.saturating_sub(1),
            40 => (self.cursor + 1).min(last),
            33 => self.cursor.saturating_sub(self.visible),
            34 => (self.cursor + self.visible).min(last),
            _ => return,
        };
        self.first = self
            .first
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(self.visible));
    }
    fn scroll(&mut self, delta: i32) {
        self.first =
            (self.first as i32 + delta).clamp(0, (self.key.count() - self.visible) as i32) as usize;
        self.cursor = self.cursor.clamp(self.first, self.first + self.visible - 1);
    }
    unsafe fn paint(&self, dc: HDC, pointer: Option<(i32, i32)>) {
        let (x, y) = (self.x, self.y);
        let height = self.height();
        round(
            dc,
            x + 2,
            y + 3,
            SELECT_WIDTH,
            height + 8,
            9,
            0x08080a,
            0x08080a,
        );
        round(dc, x, y, SELECT_WIDTH, height + 8, 9, 0x202026, 0x50505b);
        let hover = pointer.and_then(|(px, py)| self.hit(px, py));
        for i in self.first..self.first + self.visible {
            let top = y + 4 + (i - self.first) as i32 * OPTION_HEIGHT;
            if i == self.cursor || hover == Some(i) {
                let fill = if i == self.cursor { 0x38383f } else { 0x2c2c33 };
                round(
                    dc,
                    x + 4,
                    top,
                    SELECT_WIDTH - 10,
                    OPTION_HEIGHT,
                    5,
                    fill,
                    fill,
                );
            }
            let selected = i == self.selected;
            if selected {
                label(dc, x + 5, top, 22, OPTION_HEIGHT, "✓", ACCENT, true);
            }
            label(
                dc,
                x + 29,
                top,
                SELECT_WIDTH - 40,
                OPTION_HEIGHT,
                &self.key.option(i),
                if selected { 0xffa465 } else { WHITE },
                false,
            );
        }
        if self.visible < self.key.count() {
            let thumb = height * self.visible as i32 / self.key.count() as i32;
            let offset =
                (height - thumb) * self.first as i32 / (self.key.count() - self.visible) as i32;
            rect(dc, x + SELECT_WIDTH - 5, y + 4 + offset, 3, thumb, 0x85858f);
        }
    }
}

pub(super) struct Panel {
    pub open: bool,
    clock_minute: u64,
    find: HWND,
    editor: HWND,
    editing: Option<Item>,
    error: Option<String>,
    page: Page,
    query: String,
    scroll: i32,
    focus: Option<usize>,
    failed: bool,
    dropdown: Option<Dropdown>,
}
impl Panel {
    pub fn new(find: HWND, editor: HWND) -> Self {
        Self {
            open: false,
            clock_minute: 0,
            find,
            editor,
            editing: None,
            error: None,
            page: Appearance,
            query: String::new(),
            scroll: 0,
            focus: None,
            failed: false,
            dropdown: None,
        }
    }
    pub unsafe fn resize(&self, w: i32, h: i32) {
        MoveWindow(self.editor, 34, 132, (w - 68).max(30), (h - 210).max(30), 1);
        MoveWindow(
            self.find,
            left(w) + 50,
            55,
            (w - left(w) - 104).max(32),
            23,
            1,
        );
    }
    pub(super) fn clock_changed(&mut self) -> bool {
        let minute = auth::now() / 60;
        if minute == self.clock_minute {
            return false;
        }
        self.clock_minute = minute;
        self.page == Application || !self.query.is_empty()
    }
    unsafe fn rows(&mut self) -> Vec<usize> {
        let query = read(self.find);
        if self.query != query {
            self.dropdown = None;
            self.query = query;
            self.scroll = 0;
            self.focus = None;
        }
        results(self.page, &self.query)
    }
    fn max_scroll(&self, rows: &[usize], h: i32) -> i32 {
        let extra = match self.page {
            _ if !self.query.trim().is_empty() => 0,
            Appearance => 216,
            Buffers => 68,
            _ => 0,
        };
        (row_offset(rows, rows.len()) + extra - (h - FOOT - TOP)).max(0)
    }
}

enum Control {
    Toggle(bool),
    Choice(usize),
    Button(&'static str),
    Status,
}
use Control::*;
impl App {
    pub(super) unsafe fn open_panel(&mut self, page: Page) {
        self.card = None;
        self.close_picker();
        self.panel.dropdown = None;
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
        self.panel.dropdown = None;
        self.panel.open = false;
        self.panel.editing = None;
        ShowWindow(self.panel.editor, SW_HIDE);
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
    fn update_status(&self) -> (String, u32) {
        if self.downloading {
            return ("Updating…".into(), MUTED);
        }
        if self.checking {
            return ("Checking…".into(), MUTED);
        }
        if let Some(release) = &self.release {
            return (format!("v0.2.{} available", release.number), 0x52df89);
        }
        if !self.checked_this_session {
            return ("Not checked yet".into(), MUTED);
        }
        if self.last_check.as_ref().is_some_and(|check| check.failed) {
            return ("Check failed".into(), ACCENT);
        }
        ("Up to date".into(), 0x52df89)
    }
    fn control(&self, key: Item) -> Control {
        let p = &self.prefs;
        match key {
            Theme => Choice(p.theme),
            Font => Choice(p.family),
            BadgeSize => Choice(
                BADGE_SIZES
                    .iter()
                    .position(|n| *n == p.badge_px)
                    .unwrap_or(0),
            ),
            EmoteSize => Choice(
                EMOTE_HEIGHTS
                    .iter()
                    .position(|n| *n == p.emote_px)
                    .unwrap_or(0),
            ),
            Zoom => Choice((self.size - 10) as usize),
            Spacing => Choice(p.density),
            Badges => Toggle(p.badges),
            Highlights => Toggle(p.highlights),
            Emotes => Toggle(p.emotes),
            Suggestions => Toggle(p.suggestions),
            SuggestionHold => Choice(
                SUGGESTION_SECONDS
                    .iter()
                    .position(|&s| s == p.suggestion_seconds)
                    .unwrap(),
            ),
            Pause => Choice(
                pacing::MODES
                    .iter()
                    .position(|m| *m == self.pacing.mode)
                    .unwrap(),
            ),
            Hover => Toggle(self.pacing.hover),
            HistorySize => Choice(LIMITS.iter().position(|n| *n == p.limit).unwrap()),
            UpdateFrequency => Choice(
                CHECKS
                    .iter()
                    .position(|&(value, _)| value == p.update_checks)
                    .unwrap(),
            ),
            Wheel => Choice((p.wheel - 1) as usize),
            LoginTo(i) => Button(if self.refreshing[i] {
                "Restoring"
            } else if self.logins[i].token.is_empty() {
                "Sign in"
            } else {
                "Sign out"
            }),
            Moderation => Button("Authorize"),
            Reasons | Durations => Button("Edit"),
            Api => Button("Open"),
            Reconnect => Button("Reconnect"),
            InstallUpdate if self.release.is_some() && !self.downloading && !self.checking => {
                Button("Update")
            }
            InstallUpdate => Status,
            Updates => Button(if self.checking {
                "Checking…"
            } else {
                "Check now"
            }),
        }
    }
    unsafe fn activate(&mut self, key: Item, offset: i32, w: i32, h: i32) {
        if let Choice(current) = self.control(key) {
            let y = TOP + offset - self.panel.scroll;
            self.panel.dropdown = Some(Dropdown::new(key, current, y, w, h));
            self.update();
        } else {
            self.change(key, 0);
        }
    }
    unsafe fn change(&mut self, key: Item, index: usize) {
        let p = &mut self.prefs;
        match key {
            Reasons | Durations => {
                self.panel.editing = Some(key);
                self.panel.error = None;
                ShowWindow(self.panel.find, SW_HIDE);
                let values = if key == Durations {
                    &p.durations
                } else {
                    &p.reasons
                };
                set(self.panel.editor, &values.join("\r\n"));
                ShowWindow(self.panel.editor, SW_SHOW);
                SetFocus(self.panel.editor);
                self.update();
                return;
            }
            Theme => p.theme = index,
            Font => {
                p.family = index;
                self.zoom(self.size);
            }
            BadgeSize => p.badge_px = BADGE_SIZES[index],
            EmoteSize => p.emote_px = EMOTE_HEIGHTS[index],
            Zoom => self.zoom(10 + index as i32),
            Spacing => p.density = index,
            Badges => p.badges = !p.badges,
            Highlights => p.highlights = !p.highlights,
            Emotes => p.emotes = !p.emotes,
            Suggestions => {
                p.suggestions = !p.suggestions;
                clear_preview(self.input);
            }
            SuggestionHold => {
                p.suggestion_seconds = SUGGESTION_SECONDS[index];
                clear_preview(self.input);
            }
            Pause => self.pacing.mode = pacing::MODES[index],
            Hover => self.pacing.hover = !self.pacing.hover,
            UpdateFrequency => {
                p.update_checks = CHECKS[index].0;
                self.next_check = p.next_update_check(Instant::now(), false);
            }
            Wheel => p.wheel = index as i32 + 1,
            HistorySize => {
                p.limit = LIMITS[index];
                for room in &mut self.rooms {
                    room.set_limit(p.limit);
                }
            }
            InstallUpdate => {
                if matches!(self.control(key), Button(_)) {
                    self.begin_update();
                }
                return;
            }
            Updates => {
                self.check(true);
                return;
            }
            LoginTo(_) | Moderation | Api | Reconnect => {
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
                    Moderation => self.start_sign_in(0, true),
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
    unsafe fn finish_presets(&mut self, save: bool) {
        if save {
            let text = read(self.panel.editor);
            let mut prefs = self.prefs.clone();
            if self.panel.editing == Some(Durations) {
                match commands::duration_lines(&text) {
                    Ok(values) if values.join("\r\n").len() <= 900 => prefs.durations = values,
                    Ok(_) => {
                        self.panel.error =
                            Some("Too many durations. Remove a few and save again.".into());
                        self.update();
                        return;
                    }
                    Err(line) => {
                        self.panel.error =
                            Some(format!("Line {line} needs a duration from 1s to 14d."));
                        self.update();
                        return;
                    }
                }
            } else {
                let Some(reasons) = reason_lines(&text) else {
                    self.panel.error = Some("Each reason must be 500 characters or fewer.".into());
                    self.update();
                    return;
                };
                prefs.reasons = reasons;
            }
            if !self.testing && prefs.save(&auth::dir().join("preferences.json")).is_err() {
                self.panel.error = Some("Could not save changes. Please try again.".into());
                self.update();
                return;
            }
            self.prefs = prefs;
            self.suggestions = Default::default();
            self.panel.failed = false;
        }
        self.panel.editing = None;
        ShowWindow(self.panel.editor, SW_HIDE);
        ShowWindow(self.panel.find, SW_SHOW);
        SetFocus(self.panel.find);
        self.update();
    }
    pub(super) unsafe fn panel_scroll(&mut self, delta: i32) {
        if self.panel.editing.is_some() {
            SendMessageW(self.panel.editor, 0xb6, 0, (delta.signum() * 3) as isize);
            return;
        }
        if let Some(menu) = &mut self.panel.dropdown {
            menu.scroll(delta.signum() * 3);
            self.update();
            return;
        }
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        let rows = self.panel.rows();
        self.panel.scroll =
            (self.panel.scroll + delta).clamp(0, self.panel.max_scroll(&rows, r.bottom));
        self.update()
    }
    pub(super) unsafe fn panel_key(&mut self, k: u32, ctrl: bool) -> bool {
        if self.panel.editing.is_some() {
            match (ctrl, k) {
                (_, 27) => self.finish_presets(false),
                (true, 83 | 13) => self.finish_presets(true),
                (_, 9) => return true,
                _ => return ctrl && completion::shortcut(self.panel.editor, k),
            }
            return true;
        }
        let find = self.panel.find;
        if GetFocus() == find {
            self.panel.dropdown = None;
        }
        if let Some(mut menu) = self.panel.dropdown.take() {
            match k {
                27 => {}
                13 | 32 => self.change(menu.key, menu.cursor),
                9 | 70 if ctrl || k == 9 => return self.panel_key(k, ctrl),
                _ => {
                    menu.navigate(k);
                    self.panel.dropdown = Some(menu);
                }
            }
            self.update();
            return true;
        }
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
            self.panel.focus = None;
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
                let y = row_offset(&rows, i);
                self.panel.scroll = self
                    .panel
                    .scroll
                    .min(y)
                    .max(y + row_height(ITEMS[rows[i]].1) - (r.bottom - FOOT - TOP))
                    .max(0);
            }
            13 | 32 if self.panel.focus.is_some() && GetFocus() != find => {
                let row = self.panel.focus.unwrap();
                if let Some(&i) = rows.get(row) {
                    let mut r = RECT::default();
                    GetClientRect(self.hw, &mut r);
                    let y = row_offset(&rows, row);
                    self.panel.scroll = self
                        .panel
                        .scroll
                        .min(y)
                        .max(y + row_height(ITEMS[i].1) - (r.bottom - FOOT - TOP))
                        .max(0);
                    self.activate(ITEMS[i].1, y, r.right, r.bottom);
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
        if self.panel.editing.is_some() {
            if (h - 50..h - 16).contains(&y) {
                if (w - 108..w - 22).contains(&x) {
                    self.finish_presets(true);
                } else if (w - 204..w - 118).contains(&x) {
                    self.finish_presets(false);
                } else if (20..175).contains(&x) {
                    let values = if self.panel.editing == Some(Durations) {
                        commands::default_durations()
                    } else {
                        default_reasons()
                    };
                    set(self.panel.editor, &values.join("\r\n"));
                    self.panel.error = None;
                    self.update();
                }
            }
            return;
        }
        if let Some(mut menu) = self.panel.dropdown.take() {
            if let Some(i) = menu.hit(x, y) {
                if menu.visible < menu.key.count() && x >= menu.x + SELECT_WIDTH - 9 {
                    let target = (y - menu.y - 4) * menu.key.count() as i32 / menu.height();
                    menu.scroll(target - menu.first as i32 - menu.visible as i32 / 2);
                    self.panel.dropdown = Some(menu);
                } else {
                    self.change(menu.key, i);
                }
            }
            self.update();
            return;
        }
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

        if x >= w - 14 {
            let max = self.panel.max_scroll(&rows, h);
            let track = (h - FOOT - TOP).max(1);
            self.panel.scroll = ((y - TOP) * (track + max) / track - track / 2).clamp(0, max);
            self.update();
            return;
        }
        let pos = y - TOP + self.panel.scroll;
        let mut offset = 0;
        let Some(i) = rows.iter().position(|&index| {
            if pos < offset + row_height(ITEMS[index].1) {
                return true;
            }
            offset += row_height(ITEMS[index].1);
            false
        }) else {
            return;
        };
        if x < side + 16 || pos - offset >= ROW - 5 {
            return;
        }
        if let Some(&idx) = rows.get(i) {
            let key = ITEMS[idx].1;
            self.panel.focus = Some(i);
            SetFocus(self.hw);
            let right = w - 29;
            match self.control(key) {
                Toggle(_) => self.change(key, 0),
                Button(_)
                    if (right - 104..right).contains(&x)
                        && (key != InstallUpdate || (13..46).contains(&(pos - offset))) =>
                {
                    self.change(key, 0)
                }
                Choice(_) if (right - SELECT_WIDTH..right).contains(&x) => {
                    self.activate(key, offset, w, h)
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
        if !self.reduced.is_empty() {
            self.refresh_spam();
        }
        for source in &mut self.linked {
            source.set_limit(limit);
        }
        self.advance_scroll(self.visible_len(), Instant::now());
    }
}
impl App {
    pub(super) unsafe fn paint_panel(&mut self, dc: HDC, w: i32, h: i32) {
        if self.panel.editing.is_some() {
            rect(dc, 0, chrome::HEIGHT, w, h - chrome::HEIGHT, 0x101013);
            SelectObject(dc, self.title_font);
            let (title, help) = if self.panel.editing == Some(Durations) {
                (
                    "Timeout durations",
                    "One per line, e.g. 30s, 5m, 2h or 1d. Max 14 days.",
                )
            } else {
                (
                    "Moderation reasons",
                    "One per line. Clear the list to disable suggestions.",
                )
            };
            label(dc, 22, 48, w - 44, 32, title, WHITE, false);
            SelectObject(dc, self.body_font);
            let hint = self.panel.error.as_deref().unwrap_or(help);
            label(
                dc,
                22,
                80,
                w - 44,
                30,
                hint,
                if self.panel.error.is_some() {
                    ACCENT
                } else {
                    MUTED
                },
                false,
            );
            round(dc, 22, 120, w - 44, h - 186, 8, FIELD, 0x414149);
            SelectObject(dc, self.small);
            label(dc, 20, h - 50, 155, 34, "Restore defaults", MUTED, false);
            label(dc, w - 204, h - 50, 86, 34, "Cancel", WHITE, true);
            round(dc, w - 108, h - 50, 86, 34, 8, ACCENT, ACCENT);
            label(dc, w - 108, h - 50, 86, 34, "Save", 0x20150e, true);
            return;
        }
        let side = left(w);
        let rows = self.panel.rows();
        if GetFocus() == self.panel.find
            || self
                .panel
                .dropdown
                .as_ref()
                .is_some_and(|menu| menu.window != (w, h))
        {
            self.panel.dropdown = None;
        }
        let query = !self.panel.query.trim().is_empty();
        let max = self.panel.max_scroll(&rows, h);
        self.panel.scroll = self.panel.scroll.min(max);
        let small = font(14, false);
        let old = SelectObject(dc, self.title_font);
        let orange = 0xff995c;
        let muted = 0xa4a5b1;
        let right = w - 29;
        rect(dc, 0, chrome::HEIGHT, w, h - chrome::HEIGHT, 0x101013);
        rect(dc, 0, chrome::HEIGHT, side, h - chrome::HEIGHT, 0x17171b);
        rect(dc, side, chrome::HEIGHT, 1, h - chrome::HEIGHT, 0x29292f);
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
            let y = TOP + row_offset(&rows, i) - self.panel.scroll;
            if y + row_height(ITEMS[index].1) <= TOP || y >= h - FOOT {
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
                Status => 0,
                Choice(_) => SELECT_WIDTH,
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
            let compact =
                key == Updates || (tw < 190 && !matches!(key, LoginTo(_) | InstallUpdate));
            let status;
            let (title, tint) = if key == InstallUpdate {
                status = self.update_status();
                (status.0.as_str(), status.1)
            } else {
                (title, WHITE)
            };
            label(
                dc,
                tx,
                y + if compact { 0 } else { 7 },
                tw,
                if compact { 58 } else { 22 },
                title,
                tint,
                false,
            );
            SelectObject(dc, small);
            let detail = match key {
                LoginTo(idx) if !self.logins[idx].name.is_empty() => {
                    format!("Signed in as {}", self.logins[idx].name)
                }
                InstallUpdate => format!("Installed v0.2.{}", crate::update::build()),
                Pause => match self.pacing.mode {
                    pacing::Mode::Off => "Continuous scrolling".into(),
                    pacing::Mode::Light => "Reading breaks up to 1 second".into(),
                    pacing::Mode::Balanced => "Reading breaks up to 2 seconds".into(),
                    pacing::Mode::Relaxed => "Reading breaks up to 2.5 seconds".into(),
                },
                _ => hint.to_string(),
            };
            if key == Updates {
                let (last, next) = self.update_times(Instant::now(), std::time::SystemTime::now());
                let last_label = if self.last_check.as_ref().is_some_and(|c| c.failed) {
                    "Last check failed"
                } else {
                    "Last checked"
                };
                for (dy, title, value) in [(58, last_label, last), (80, "Next auto check", next)] {
                    label(dc, tx, y + dy, 114, 22, title, muted, false);
                    label(
                        dc,
                        tx + 114,
                        y + dy,
                        right - tx - 114,
                        22,
                        &value,
                        WHITE,
                        false,
                    );
                }
            }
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
                    let open = self.panel.dropdown.as_ref().is_some_and(|m| m.key == key);
                    round(
                        dc,
                        right - SELECT_WIDTH,
                        y + 13,
                        SELECT_WIDTH,
                        33,
                        8,
                        0x28282f,
                        if open { ACCENT } else { 0x414149 },
                    );
                    label(
                        dc,
                        right - SELECT_WIDTH + 12,
                        y + 13,
                        SELECT_WIDTH - 40,
                        33,
                        &key.option(value),
                        WHITE,
                        false,
                    );
                    label(
                        dc,
                        right - 30,
                        y + 13,
                        25,
                        33,
                        if open { "▴" } else { "▾" },
                        orange,
                        true,
                    );
                }
                Status => {}
                Button(text) if key == InstallUpdate => {
                    round(dc, right - 104, y + 13, 104, 33, 8, 0x52df89, 0x52df89);
                    glyph::update(dc, right - 84, y + 29, 8, 0x0d2617);
                    SelectObject(dc, self.small);
                    label(dc, right - 77, y + 13, 70, 33, text, 0x0d2617, true);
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
            let emote = self.prefs.emote_height(self.size);
            let badge = if self.prefs.badges {
                self.prefs.badge_size(self.size)
            } else {
                0
            };
            let first = line.max(emote.max(badge) + 7);
            round(
                dc,
                x,
                y + 34,
                w - x - 16,
                first + line + 14,
                10,
                self.prefs.background(),
                0x323239,
            );
            let tx = x + 14 + if self.prefs.badges { badge + 4 } else { 0 };
            for (i, name, text, color) in [
                (0, "Luna:", "What a play!", 0x76dafc),
                (1, "Kai:", "One more round?", 0xf1a2d0),
            ] {
                let top = y + 41 + i * first;
                let line = if i == 0 { first } else { line };
                if i == 0 && self.prefs.badges {
                    glyph::star(
                        dc,
                        x + 14 + badge / 2,
                        top + line / 2,
                        badge / 2,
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
                let end = w - 26;
                if i == 0 {
                    let chars = wide(text);
                    GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32 - 1, &mut size);
                    let ex = (start + size.cx + self.size / 3).min(end - emote);
                    if ex - start > 24 {
                        label(dc, start, top, ex - start - 4, line, text, WHITE, false);
                    }
                    glyph::smile(dc, ex + emote / 2, top + line / 2, emote / 2, 0xffc15a);
                } else {
                    label(dc, start, top, end - start, line, text, WHITE, false);
                }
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
        if let Some(menu) = &self.panel.dropdown {
            SelectObject(dc, small);
            menu.paint(dc, self.pointer);
        }
        SelectObject(dc, old);
        DeleteObject(small);
    }
}
pub(super) unsafe fn check(a: &mut App) {
    set(a.input, "keep draft");
    a.click(a.width() - 126, 15);
    assert!(a.panel.open);
    let previous = a.size;
    let dc = GetDC(a.hw);
    a.paint(dc, 740, 800);
    a.panel_click(740 - 42, TOP + ROW * 2 + 25, 740, 800);
    assert!(a.panel.open);
    assert_eq!(a.size, previous);
    assert!(a.panel.dropdown.is_some());
    a.paint(dc, 740, 800);
    a.panel_key(40, false);
    a.panel_key(27, false);
    assert!(a.panel.open && a.panel.dropdown.is_none());
    assert_eq!(a.size, previous);
    a.panel_key(13, false);
    a.panel_key(40, false);
    a.panel_key(13, false);
    assert_eq!(a.size, (previous + 1).min(36));
    let text_size = a.size;
    a.panel_click(740 - 50, TOP + ROW * 3 + 25, 740, 800);
    a.paint(dc, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    assert_eq!(menu.key, EmoteSize);
    let (x, y) = (menu.x + 35, menu.y + 4 + OPTION_HEIGHT * 8 + 10);
    a.panel_click(x, y, 740, 800);
    assert_eq!(a.prefs.emote_height(a.size), 64);
    assert_eq!(a.size, text_size);
    a.paint(dc, 740, 800);
    a.panel_click(740 - 50, TOP + ROW * 4 + 25, 740, 800);
    a.paint(dc, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    assert_eq!(menu.key, BadgeSize);
    let (x, y) = (menu.x + 35, menu.y + 4 + OPTION_HEIGHT * 7 + 10);
    a.panel_click(x, y, 740, 800);
    assert_eq!(a.prefs.badge_size(a.size), 32);
    assert_eq!(a.prefs.emote_height(a.size), 64);
    assert_eq!(a.size, text_size);
    a.paint(dc, 740, 800);
    a.panel_click(480 - 50, TOP + 25, 480, 320);
    a.paint(dc, 480, 320);
    assert!(a.panel.dropdown.is_some());
    a.panel_click(200, 110, 480, 320);
    assert!(a.panel.dropdown.is_none());
    a.open_panel(Chat);
    a.panel_click(740 - 50, TOP + 3 * ROW + 25, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    assert_eq!(menu.key, SuggestionHold);
    assert_eq!(menu.selected, 1);
    let (x, y) = (menu.x + 35, menu.y + 4 + OPTION_HEIGHT * 3 + 10);
    a.panel_click(x, y, 740, 800);
    assert_eq!(a.prefs.suggestion_seconds, 5);
    a.open_panel(Buffers);
    a.panel_click(740 - 155, TOP + 25, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    let (x, y) = (menu.x + 40, menu.y + 4 + OPTION_HEIGHT + 10);
    a.panel_click(x, y, 740, 800);
    assert!(a.panel.dropdown.is_none());
    assert_eq!(a.prefs.limit, 200);
    assert!(
        a.rooms
            .iter()
            .flat_map(|r| r.sources())
            .all(|r| r.limit == 200)
    );
    a.paint(dc, 480, 320);
    a.open_panel(Application);
    let now = Instant::now();
    let wall = std::time::SystemTime::now();
    let seconds = wall
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let today = local_time(seconds).unwrap();
    assert_eq!(a.update_times(now, wall).0, "Never");
    a.last_check = Some(LastCheck {
        at: seconds,
        failed: false,
    });
    a.next_check = a.prefs.next_update_check(now, false);
    assert_eq!(
        a.update_times(now, wall),
        (
            check_time(seconds, &today),
            check_time(seconds + 900, &today)
        )
    );
    assert_eq!(a.update_status().0, "Not checked yet");
    a.checking = true;
    assert_eq!(a.update_status().0, "Checking…");
    a.checking = false;
    a.checked_this_session = true;
    a.last_check.as_mut().unwrap().failed = true;
    assert_eq!(a.update_status().0, "Check failed");
    a.last_check.as_mut().unwrap().failed = false;
    assert_eq!(a.update_status().0, "Up to date");
    assert!(matches!(a.control(InstallUpdate), Status));
    a.paint(dc, 480, 480);
    a.release = Some(crate::update::sample_release(68));
    assert_eq!(a.update_status().0, "v0.2.68 available");
    assert!(matches!(a.control(InstallUpdate), Button("Update")));
    a.paint(dc, 480, 480);
    a.pending = true;
    a.panel_click(400, TOP + ROW + 28, 480, 480);
    a.pending = false;
    assert!(!a.panel.open && !a.downloading);
    assert!(a.notice.contains("sign-in"));
    assert_eq!(read(a.input), "keep draft");
    a.release = None;
    a.open_panel(Application);
    a.panel_click(690, TOP + 2 * ROW + row_height(Updates) + 25, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    assert_eq!(menu.key, UpdateFrequency);
    assert_eq!(menu.selected, 1);
    a.paint(dc, 740, 800);
    let menu = a.panel.dropdown.as_ref().unwrap();
    let (x, y) = (menu.x + 40, menu.y + 4 + 2 * OPTION_HEIGHT + 10);
    let start = Instant::now();
    a.panel_click(x, y, 740, 800);
    assert_eq!(a.prefs.update_checks, Schedule::Every(30));
    let wait = std::time::Duration::from_secs(1800);
    assert!((start + wait..=Instant::now() + wait).contains(&a.next_check.unwrap()));
    a.change(UpdateFrequency, CHECKS.len() - 1);
    assert!(a.next_check.is_none());
    assert_eq!(a.update_times(now, wall).1, "Manual only");
    a.change(UpdateFrequency, CHECKS.len() - 2);
    assert_eq!(a.update_times(now, wall).1, "Next launch");
    a.change(UpdateFrequency, 1);
    assert!(a.next_check.is_some());
    a.open_panel(Buffers);
    a.change(Reasons, 0);
    assert_eq!(a.panel.editing, Some(Reasons));
    a.paint(dc, 480, 320);
    set(a.panel.editor, "Spam\r\nRepeated links\r\nspam");
    a.panel_click(420, 285, 480, 320);
    assert!(a.panel.editing.is_none());
    assert_eq!(a.prefs.reasons, ["Spam", "Repeated links"]);
    a.change(Reasons, 0);
    a.panel_click(70, 285, 480, 320);
    assert_eq!(read(a.panel.editor), default_reasons().join("\r\n"));
    a.panel_key(27, false);
    assert_eq!(a.prefs.reasons, ["Spam", "Repeated links"]);
    a.change(Reasons, 0);
    set(a.panel.editor, "");
    a.panel_key(83, true);
    assert!(a.prefs.reasons.is_empty());
    a.change(Durations, 0);
    assert_eq!(read(a.panel.editor), "10s\r\n1m\r\n5m\r\n10m");
    set(a.panel.editor, "30s\r\n15d");
    a.panel_key(83, true);
    assert_eq!(a.panel.editing, Some(Durations));
    assert!(a.panel.error.as_ref().unwrap().contains("Line 2"));
    assert_eq!(a.prefs.durations, commands::default_durations());
    set(a.panel.editor, "2h\r\n30s\r\n120m\r\n1d");
    a.panel_click(420, 285, 480, 320);
    assert_eq!(a.prefs.durations, ["2h", "30s", "1d"]);
    assert!(a.prefs.reasons.is_empty());
    a.change(Durations, 0);
    a.panel_click(70, 285, 480, 320);
    assert_eq!(
        read(a.panel.editor),
        commands::default_durations().join("\r\n")
    );
    a.panel_key(27, false);
    assert_eq!(a.prefs.durations, ["2h", "30s", "1d"]);
    a.change(Durations, 0);
    set(a.panel.editor, "");
    a.panel_key(83, true);
    assert!(a.prefs.durations.is_empty());
    set(a.panel.find, "twitch");
    assert_eq!(
        a.panel
            .rows()
            .into_iter()
            .map(|i| ITEMS[i].1)
            .collect::<Vec<_>>(),
        [LoginTo(0), Moderation]
    );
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
    fn dropdown_bounds_and_navigation() {
        for h in [320, 400, 800] {
            for y in (TOP - ROW..h - FOOT).step_by(10) {
                for key in [
                    Zoom,
                    EmoteSize,
                    BadgeSize,
                    Theme,
                    Font,
                    Pause,
                    HistorySize,
                    Wheel,
                    UpdateFrequency,
                    SuggestionHold,
                    Spacing,
                ] {
                    let last = key.count() - 1;
                    let mut menu = Dropdown::new(key, last, y, 480, h);
                    assert!(menu.y >= 85 && menu.y + menu.height() + 8 <= h);
                    assert_eq!(menu.hit(menu.x + 10, menu.y + menu.height()), Some(last));
                    menu.navigate(36);
                    assert_eq!(menu.hit(menu.x + 10, menu.y + 5), Some(0));
                    menu.navigate(35);
                    assert_eq!(menu.cursor, last);
                    menu.scroll(-100);
                    assert_eq!(menu.first, 0);
                    assert_eq!(menu.selected, last);
                }
            }
        }
    }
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
        assert_eq!(ITEMS[results(Chat, "buffers history")[0]].1, HistorySize);
        assert_eq!(ITEMS[results(Chat, "emote size")[0]].1, EmoteSize);
        assert_eq!(ITEMS[results(Chat, "badge size")[0]].1, BadgeSize);
        assert!(results(Accounts, "unrelated").is_empty());
    }
    #[test]
    fn update_time_display() {
        let today = local_time(1700000000).unwrap();
        assert!(check_time(1700000000, &today).starts_with("Today "));
        assert!(!check_time(1700000000 + 2 * 86400, &today).starts_with("Today "));
        assert_eq!(check_time(u64::MAX, &today), "Unavailable");
        let record = LastCheck::record(true, true);
        let loaded: LastCheck =
            serde_json::from_slice(&serde_json::to_vec(&record).unwrap()).unwrap();
        assert!(loaded.failed);
        assert_eq!(loaded.at, record.at);
    }
    #[test]
    fn update_check_deadlines() {
        let now = Instant::now();
        for &(schedule, _) in CHECKS {
            let p = Prefs {
                update_checks: schedule,
                ..Default::default()
            };
            assert_eq!(
                p.next_update_check(now, true),
                (schedule != Schedule::Manual).then_some(now)
            );
            let expected = match schedule {
                Schedule::Every(minutes) => Some(u64::from(minutes) * 60),
                _ => None,
            };
            assert_eq!(
                p.next_update_check(now, false)
                    .map(|t| t.duration_since(now).as_secs()),
                expected
            );
        }
    }
    #[test]
    fn settings_round_trip_and_bounds() {
        let file =
            std::env::temp_dir().join(format!("rusterino-prefs-{}.json", std::process::id()));
        let p = Prefs {
            reasons: vec!["Repeated links".into(), "Spoilers".into()],
            durations: vec!["2h".into(), "30s".into(), "1d".into()],
            update_checks: Schedule::Every(240),
            suggestion_seconds: 5,
            family: 2,
            emote_px: 48,
            badge_px: 40,
            limit: 500,
            emotes: false,
            ..Default::default()
        };
        p.save(&file).unwrap();
        assert_eq!(Prefs::from_path(&file), p);
        let loaded = Prefs::from_path(&file);
        assert_eq!(commands::List::Duration.matches("2", &loaded), [0]);
        assert_eq!(
            commands::List::Duration.row(0, &loaded).unwrap().1,
            "2 hours"
        );
        assert_eq!(commands::List::Duration.row(2, &loaded).unwrap().1, "1 day");
        assert_eq!(p.badge_size(10), 40);
        assert_eq!(p.badge_size(36), 40);
        assert_eq!(p.emote_height(10), 48);
        assert_eq!(p.emote_height(36), 48);
        fs::write(&file, b"{}").unwrap();
        let old = Prefs::from_path(&file);
        assert_eq!(old.update_checks, Schedule::Every(15));
        assert_eq!(old.suggestion_seconds, 2);
        fs::write(&file, br#"{"suggestion_seconds":999,"suggestions":false}"#).unwrap();
        let invalid = Prefs::from_path(&file);
        assert_eq!(invalid.suggestion_seconds, 2);
        assert!(!invalid.suggestions);
        assert_eq!(old.durations, commands::default_durations());
        assert_eq!(old.reasons, default_reasons());
        assert_eq!(old.badge_size(10), 22);
        assert_eq!(old.badge_size(16), 22);
        assert_eq!(old.emote_height(16), 40);
        assert_eq!(old.badge_size(18), 22);
        assert_eq!(old.badge_size(36), 36);
        assert_eq!(old.emote_height(18), 40);
        assert_eq!(old.emote_height(36), 72);
        fs::write(
            &file,
            br#"{"badge_px":999,"emote_px":999,"wheel":-30,"family":900,"limit":99999}"#,
        )
        .unwrap();
        let p = Prefs::from_path(&file);
        assert_eq!(p.badge_size(27), 31);
        assert_eq!(p.emote_height(27), 54);
        assert_eq!((p.wheel, p.font(), p.limit), (1, "Consolas", DEFAULT_LIMIT));
        fs::remove_file(file).unwrap();
    }
}
