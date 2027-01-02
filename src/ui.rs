#![allow(unsafe_op_in_unsafe_fn)]
mod cache;
mod chrome;
mod commands;
mod completion;
mod composer;
mod emoji;
mod glyph;
mod grid;
mod groups;
mod pacing;
mod picker;
mod picker_test;
mod profile;
mod replay;
mod replies;
mod scroll;
mod settings;
mod spam;
mod tabs;
mod threads;
mod update_drafts;
use crate::{
    auth,
    chat::*,
    emotes::{self, Bitmap},
    selection::{self, History, Point, Range, Selection, Span},
};
use cache::Cache;
use std::{
    collections::{HashMap, VecDeque},
    ptr::{null, null_mut},
    sync::mpsc::*,
    thread,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const BG: u32 = 0x0b0b0d;
const PANEL: u32 = 0x1b1b1f;
const COMPOSER_HEIGHT: i32 = 56;
use composer::height as composer_height;
const EMOTE_BUTTON_WIDTH: i32 = 40;
const FIELD: u32 = 0x151517;
const MUTED: u32 = 0xa7aabb;
const WHITE: u32 = 0xf1f1f6;
const ACCENT: u32 = 0xff893d;
const COLORS: [u32; 3] = [0xb995ff, 0x69e577, 0xff797d];
unsafe fn round(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, fill: u32, border: u32) {
    let oldbrush = SelectObject(dc, GetStockObject(DC_BRUSH));
    let oldpen = SelectObject(dc, GetStockObject(DC_PEN));
    SetDCBrushColor(dc, rgb(fill));
    SetDCPenColor(dc, rgb(border));
    RoundRect(dc, x, y, x + w, y + h, 2 * r, 2 * r);
    SelectObject(dc, oldbrush);
    SelectObject(dc, oldpen);
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
unsafe fn rect(dc: HDC, x: i32, y: i32, w: i32, h: i32, c: u32) {
    let b = CreateSolidBrush(rgb(c));
    FillRect(
        dc,
        &RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        b,
    );
    DeleteObject(b);
}
unsafe fn font(n: i32, bold: bool) -> HFONT {
    face(n, bold, "Segoe UI")
}
unsafe fn face(n: i32, bold: bool, name: &str) -> HFONT {
    CreateFontW(
        -n,
        0,
        0,
        0,
        if bold { 650 } else { 400 },
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide(name).as_ptr(),
    )
}
unsafe fn label(dc: HDC, x: i32, y: i32, w: i32, h: i32, t: &str, c: u32, center: bool) {
    SetTextColor(dc, rgb(c));
    DrawTextW(
        dc,
        wide(t).as_mut_ptr(),
        -1,
        &mut RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        DT_SINGLELINE
            | DT_VCENTER
            | DT_END_ELLIPSIS
            | DT_NOPREFIX
            | if center { DT_CENTER } else { 0 },
    );
}
unsafe fn read(hwnd: HWND) -> String {
    let mut b = [0; 1024];
    let n = GetWindowTextW(hwnd, b.as_mut_ptr(), 1024);
    String::from_utf16_lossy(&b[..n as usize])
}
unsafe fn set(hwnd: HWND, t: &str) {
    SetWindowTextW(hwnd, wide(t).as_ptr());
}
unsafe fn icon(dc: HDC, b: &Bitmap, x: i32, y: i32, w: i32, h: i32) {
    blend_pixels(dc, b.pixels(), (b.w, b.h), x, y, w, h);
}
unsafe fn blend_pixels(
    dc: HDC,
    pixels: &[u8],
    (sw, sh): (i32, i32),
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    if sw <= 0 || sh <= 0 || pixels.len() != sw as usize * sh as usize * 4 {
        return;
    }
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: sw,
        biHeight: -sh,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() {
        return;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
    let source = CreateCompatibleDC(dc);
    let old = SelectObject(source, bmp);
    AlphaBlend(
        dc,
        x,
        y,
        w,
        h,
        source,
        0,
        0,
        sw,
        sh,
        BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: 1,
        },
    );
    SelectObject(source, old);
    DeleteDC(source);
    DeleteObject(bmp);
}
#[derive(Default)]
struct Glide {
    from: f32,
    start: Option<Instant>,
    pending: usize,
}
impl Glide {
    fn position(&self, now: Instant) -> i32 {
        let Some(start) = self.start else { return 0 };
        let t = (now.saturating_duration_since(start).as_secs_f32() / 0.185).min(1.);
        (self.from * (1. - t).powi(2)).round() as i32
    }
    fn push(&mut self, height: i32, cap: i32, now: Instant) {
        self.from = (self.position(now) + height).min(cap) as f32;
        self.start = Some(now);
        self.pending = 0;
    }
}
// There is one composer per UI thread. Keep ghost text outside the native
// EDIT buffer so Copy, Enter, drafts and history see only user-entered text.
const PREVIEW_TIMER: usize = 3;
const DISMISS_HOLD: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Default)]
struct Preview {
    offered: Option<String>,
    hold_until: Option<Instant>,
    visible: Option<String>,
    painted: bool,
    opacity: f32,
    last: Option<Instant>,
}

impl Preview {
    fn follow(&mut self, winner: Option<&str>, now: Instant, hold: std::time::Duration) -> bool {
        // Renew only on a real match. Missing votes and brief rival trends
        // must neither restart the animation nor prolong a stale suggestion.
        if self.offered.as_deref() != winner && self.hold_until.is_some_and(|end| now < end) {
            return false;
        }
        self.hold_until = winner.map(|_| now + hold);
        self.change(winner, now)
    }

    fn change(&mut self, text: Option<&str>, now: Instant) -> bool {
        if self.offered.as_deref() == text {
            return false;
        }
        self.offered = text.map(str::to_owned);
        self.painted = false;
        if self.visible.is_none() {
            self.visible.clone_from(&self.offered);
        }
        self.last.get_or_insert(now);
        true
    }

    fn advance(&mut self, now: Instant) -> bool {
        let Some(last) = self.last else { return false };
        let elapsed = now.saturating_duration_since(last).as_secs_f32();
        self.last = Some(now);
        if self.visible != self.offered {
            self.opacity = (self.opacity - elapsed / 0.32).max(0.);
            if self.opacity == 0. {
                self.visible.clone_from(&self.offered);
            }
        } else {
            self.opacity = (self.opacity + elapsed / 0.14).min(1.);
        }
        if self.visible.is_none() || (self.visible == self.offered && self.opacity == 1.) {
            self.last = None;
        }
        true
    }

    fn tint(&self, color: u32) -> u32 {
        let t = self.opacity * self.opacity * (3. - 2. * self.opacity);
        let channel = |shift: u32| {
            let a = ((FIELD >> shift) & 255) as f32;
            let b = ((color >> shift) & 255) as f32;
            ((a + (b - a) * t).round() as u32) << shift
        };
        channel(16) | channel(8) | channel(0)
    }
}

#[test]
fn brief_dips_and_competing_trends_do_not_flash_the_preview() {
    let start = Instant::now();
    let at = |ms| start + std::time::Duration::from_millis(ms);
    let mut p = Preview::default();
    let hold = settings::Prefs::default().suggestion_hold();
    assert!(p.follow(Some("catJAM"), start, hold));
    p.advance(at(150));
    p.painted = true;
    for (ms, winner) in [
        (300, None),
        (700, Some("Kappa")),
        (1500, Some("catJAM")),
        (3400, None),
    ] {
        assert!(!p.follow(winner, at(ms), hold));
        assert_eq!(p.offered.as_deref(), Some("catJAM"));
        assert!(p.painted && p.last.is_none());
    }
    assert!(p.follow(None, at(3500), hold));
    assert!(!p.painted);
    p.advance(at(3660));
    assert!((p.opacity - 0.5).abs() < 0.01);
    p.advance(at(3830));
    assert!(p.visible.is_none() && p.last.is_none());
}

#[test]
fn preview_fades_without_restarting_or_accepting_stale_text() {
    let start = Instant::now();
    let at = |ms| start + std::time::Duration::from_millis(ms);
    let mut p = Preview::default();
    assert!(p.change(Some("catJAM"), start));
    assert_eq!(p.tint(WHITE), FIELD);
    p.advance(at(70));
    assert!((p.opacity - 0.5).abs() < 0.01);
    assert!(!p.change(Some("catJAM"), at(120)));
    p.advance(at(150));
    assert_eq!(p.tint(WHITE), WHITE);
    assert!(p.last.is_none());
    p.painted = true;
    assert!(p.change(None, at(200)));
    assert!(!p.painted && p.offered.is_none());
    p.advance(at(360));
    assert_eq!(p.visible.as_deref(), Some("catJAM"));
    assert!((p.opacity - 0.5).abs() < 0.01);
    p.advance(at(530));
    assert!(p.visible.is_none() && p.last.is_none());
    assert!(!p.advance(at(560)));
}

#[test]
fn preview_respects_custom_hold_before_fading() {
    let start = Instant::now();
    for seconds in [1, 3, 5, 10] {
        let mut p = Preview::default();
        let hold = std::time::Duration::from_secs(seconds);
        assert!(p.follow(Some("catJAM"), start, hold));
        assert!(!p.follow(
            None,
            start + hold - std::time::Duration::from_millis(1),
            hold
        ));
        assert!(p.follow(None, start + hold, hold));
    }
}

#[test]
fn preview_replaces_text_only_after_fading_out() {
    let mut p = Preview::default();
    let at = Instant::now();
    let ms = std::time::Duration::from_millis;
    p.change(Some("catJAM"), at);
    p.advance(at + ms(150));
    p.change(Some("Kappa"), at + ms(180));
    p.advance(at + ms(260));
    assert_eq!(p.visible.as_deref(), Some("catJAM"));
    assert!(!p.painted);
    p.advance(at + ms(510));
    assert_eq!(p.visible.as_deref(), Some("Kappa"));
    assert_eq!(p.opacity, 0.);
    p.advance(at + ms(660));
    assert!(p.last.is_none());
    assert_eq!(p.opacity, 1.);
}

thread_local! {
    static PREVIEW: std::cell::RefCell<Preview>=std::cell::RefCell::new(Preview::default());
}

// Typing, accepting, and changing rooms must clear the overlay immediately.
unsafe fn clear_preview(input: HWND) {
    if PREVIEW.with_borrow(|p| p.visible.is_some()) {
        PREVIEW.set(Preview::default());
        KillTimer(input, PREVIEW_TIMER);
        InvalidateRect(input, null(), 1);
    }
}

unsafe fn fade_preview(input: HWND, text: Option<&str>, now: Instant, hold: std::time::Duration) {
    if PREVIEW.with_borrow_mut(|p| p.follow(text, now, hold)) {
        if SetTimer(input, PREVIEW_TIMER, 15, None) == 0 {
            PREVIEW.with_borrow_mut(|p| {
                p.visible.clone_from(&p.offered);
                p.opacity = 1.;
                p.last = None;
            });
        }
        InvalidateRect(input, null(), 1);
    }
}

unsafe fn draw_preview(input: HWND, dc: HDC) {
    if dc.is_null() || GetWindowTextLengthW(input) != 0 {
        return;
    }
    let mut bounds = RECT::default();
    GetClientRect(input, &mut bounds);
    let saved = SaveDC(dc);
    SelectObject(dc, SendMessageW(input, WM_GETFONT, 0, 0) as HFONT);
    SetBkMode(dc, TRANSPARENT as i32);
    PREVIEW.with_borrow_mut(|p| {
        p.painted = false;
        let Some(text) = &p.visible else { return };
        let chars = wide(text);
        let mut sz = SIZE::default();
        if GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32 - 1, &mut sz) == 0
            || sz.cx + 54 > bounds.right
        {
            return;
        }
        label(
            dc,
            4,
            0,
            sz.cx + 3,
            bounds.bottom,
            text,
            p.tint(0xa0a1ae),
            false,
        );
        rect(dc, sz.cx + 14, 1, 36, bounds.bottom - 2, p.tint(0x424350));
        label(
            dc,
            sz.cx + 14,
            0,
            36,
            bounds.bottom,
            "Tab",
            p.tint(0xccced8),
            true,
        );
        p.painted = p.opacity > 0. && p.visible == p.offered;
    });
    RestoreDC(dc, saved);
}
thread_local! {static PLACEHOLDER:std::cell::RefCell<String>=std::cell::RefCell::new("Message".into());}
unsafe extern "system" fn composer_proc(
    input: HWND,
    m: u32,
    w: usize,
    l: isize,
    _id: usize,
    _data: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    if _id == 1 && m == WM_TIMER && w == PREVIEW_TIMER {
        let (changed, running) =
            PREVIEW.with_borrow_mut(|p| (p.advance(Instant::now()), p.last.is_some()));
        if !running {
            KillTimer(input, PREVIEW_TIMER);
        }
        if changed {
            InvalidateRect(input, null(), 1);
        }
        return 0;
    }
    // Only the message field selects the full draft. Search and channel
    // fields keep the native double-click word selection.
    if _id == 1 && m == WM_LBUTTONDBLCLK {
        SetFocus(input);
        completion::shortcut(input, 65);
        return 0;
    }
    let paste = if _id == 1 {
        composer::before(input, m, w)
    } else {
        None
    };
    let l = if _id == 1 {
        composer::mouse_position(m, w, l)
    } else {
        l
    };
    let result = DefSubclassProc(input, m, w, l);
    if _id == 1 {
        composer::after(input, m, paste);
    }
    if m == WM_PAINT && GetWindowTextLengthW(input) == 0 {
        let dc = GetDC(input);
        if _id == 1 && PREVIEW.with_borrow(|p| p.visible.is_some()) {
            draw_preview(input, dc)
        } else {
            let mut r = RECT::default();
            GetClientRect(input, &mut r);
            let saved = SaveDC(dc);
            SetBkMode(dc, TRANSPARENT as i32);
            SelectObject(dc, SendMessageW(input, WM_GETFONT, 0, 0) as HFONT);
            PLACEHOLDER.with_borrow(|s| {
                label(
                    dc,
                    4,
                    0,
                    r.right - 6,
                    r.bottom,
                    match _id {
                        1 => s,
                        2 => "Search emotes or emoji",
                        4 => "Find a setting   (Ctrl+F)",
                        _ => "Channel or live URL",
                    },
                    0x96969e,
                    false,
                )
            });
            RestoreDC(dc, saved);
        }
        ReleaseDC(input, dc);
    }
    result
}
struct Room {
    replay: Option<replay::Replay>,
    badges: crate::badges::Catalog,
    limit: usize,
    catalog: crate::catalog::Catalog,
    metrics: crate::metrics::Metrics,
    dismissed: Option<(String, Instant)>,
    arrivals: usize,
    reduced: Vec<spam::Sender>,
    linked: Vec<Room>,
    combined: bool,
    restore_mix: bool,
    glide: Glide,
    site: Site,
    name: String,
    lines: VecDeque<Line>,
    scroll: scroll::Scroll,
    held: VecDeque<Line>,
    status: String,
    icons: HashMap<String, String>,
    cmd: SyncSender<Outgoing>,
    events: Receiver<Event>,
    draft: String,
    reply: Option<replies::Reply>,
}
impl Room {
    fn placeholder(&self) {
        PLACEHOLDER.with_borrow_mut(|s| {
            *s = if self.replay.is_some() {
                "Enter H:MM:SS or paste a Twitch VOD link".into()
            } else if self.combined {
                format!("Combined • Send to {:?} #{}", self.site, self.name)
            } else {
                format!("Message #{}", self.name)
            }
        });
    }
    fn new(site: Site, name: String, login: Login) -> Self {
        let (tx, events) = sync_channel(300);
        let (cmd, rx) = sync_channel(4);
        let worker = Session {
            site,
            room: name.clone(),
            login,
            tx,
            rx,
        };
        thread::spawn(move || worker.run());
        Self::with_channels(site, name, cmd, events)
    }
    fn with_channels(
        site: Site,
        name: String,
        cmd: SyncSender<Outgoing>,
        events: Receiver<Event>,
    ) -> Self {
        Self {
            replay: None,
            badges: Default::default(),
            limit: settings::DEFAULT_LIMIT,
            glide: Glide::default(),
            arrivals: 0,
            reduced: Vec::new(),
            linked: vec![],
            combined: false,
            restore_mix: false,
            catalog: Default::default(),
            metrics: Default::default(),
            dismissed: None,
            site,
            name,
            lines: Default::default(),
            scroll: Default::default(),
            held: Default::default(),
            status: "Connecting…".into(),
            icons: Default::default(),
            cmd,
            events,
            draft: String::new(),
            reply: None,
        }
    }
    fn trend(&self, now: Instant) -> Option<&str> {
        if self.reply.is_some()
            || (self.scroll.offset > 0. && !self.scroll.automatic())
            || !(self.status.starts_with("Connected") || self.status.starts_with("Recent"))
        {
            return None;
        }
        crate::trend::winner(
            self.held
                .iter()
                .chain(&self.lines)
                .filter(|l| !l.collapsed && !l.timed_out),
            &self.icons,
            self.site,
            now,
        )
    }
    fn tick(&mut self, active: bool) -> bool {
        self.arrivals = 0;
        let mut first_new = None;
        let mut dirty = false;
        for e in self.events.try_iter().take(150) {
            dirty = true;
            match e {
                Event::Chat(mut l) => {
                    if !l.icons.is_empty() {
                        self.catalog.observe(&l.icons, self.site);
                    }
                    use std::sync::atomic::{AtomicU64, Ordering};
                    static NEXT: AtomicU64 = AtomicU64::new(1);
                    l.seq = NEXT.fetch_add(1, Ordering::Relaxed);
                    l.origin = Some(self.site);
                    self.arrivals += 1;
                    first_new.get_or_insert(l.seq);
                    if let Some(parent) = &mut l.parent
                        && let Some(original) = self
                            .lines
                            .iter()
                            .rev()
                            .chain(self.held.iter().rev())
                            .find(|m| m.id == parent.id)
                    {
                        if l.thread_root.is_none() {
                            l.thread_root = original.thread_root.clone();
                        }
                        if l.reply_login.is_empty() {
                            l.reply_login = if original.sender_login.is_empty() {
                                &original.name
                            } else {
                                &original.sender_login
                            }
                            .clone();
                        }
                        parent.snippet = original.text.chars().take(140).collect();
                    }
                    if l.thread_root.is_none()
                        && let Some(parent) = &l.parent
                    {
                        l.thread_root = Some(parent.id.as_str().into());
                    }
                    self.lines.push_back(l);
                    if self.lines.len() > self.limit {
                        self.lines.pop_front();
                    }
                }
                Event::Badges(u) => self.badges.apply(u),
                Event::Status(t) => self.status = t,
                Event::Emotes(m) => {
                    for e in &m {
                        self.icons.insert(e.name.clone(), e.url.clone());
                    }
                    self.catalog.extend(m);
                }
                Event::Remove(id) => {
                    for buffer in [&mut self.lines, &mut self.held] {
                        buffer.retain_mut(|l| {
                            if l.parent.as_ref().is_some_and(|p| p.id == id) {
                                l.parent = None;
                            }
                            l.id != id
                        });
                    }
                }
                Event::Timeout { login, user_id } => {
                    for l in self.lines.iter_mut().chain(&mut self.held) {
                        if l.from_sender(&login, &user_id) {
                            l.timed_out = true;
                        }
                    }
                }
                Event::Clear { login, user_id } => {
                    for buffer in [&mut self.lines, &mut self.held] {
                        buffer.retain_mut(|l| {
                            if !login.is_empty() && l.reply_login.eq_ignore_ascii_case(&login) {
                                l.parent = None;
                            }
                            !(login.is_empty() && user_id.is_empty())
                                && !l.from_sender(&login, &user_id)
                        });
                    }
                }
            }
        }

        if dirty && !self.reduced.is_empty() {
            self.refresh_spam();
            if let Some(first) = first_new {
                self.arrivals = self
                    .lines
                    .iter()
                    .rev()
                    .take_while(|l| l.seq >= first)
                    .filter(|l| !l.collapsed)
                    .count();
            }
        }
        if active && self.scroll.offset == 0. {
            self.glide.pending += self.arrivals;
        }
        dirty
    }
}
enum Account {
    Session(usize, Result<Login>),
    Checked(
        Result<Option<crate::update::Release>>,
        bool,
        settings::LastCheck,
    ),
    Downloaded(Result<Vec<u8>>),
    Notice(String),
    Done(usize, Result<Login>),
}
struct App {
    card: Option<profile::Card>,
    thread: Option<threads::View>,
    prefs: settings::Prefs,
    panel: settings::Panel,
    pacing: pacing::Settings,
    hover_since: Option<Instant>,
    next_preview: Instant,
    selection: Selection,
    history: History,
    frozen_shift: i32,
    refreshing: [bool; 3],
    next_refresh: Instant,
    next_prune: Instant,
    next_check: Option<Instant>,
    last_check: Option<settings::LastCheck>,
    checking: bool,
    inline_waiting: bool,
    inline_animating: bool,
    checked_this_session: bool,
    release: Option<crate::update::Release>,
    downloading: bool,
    update_error: Option<&'static str>,
    normal_launch: bool,
    fast: bool,
    hw: HWND,
    channel: HWND,
    input: HWND,
    rooms: Vec<Room>,
    closed: VecDeque<groups::ClosedTab>,
    active: usize,
    provider: usize,
    logins: [Login; 3],
    cache: Cache,
    emoji: emoji::Cache,
    size: i32,
    normal: HFONT,
    bold: HFONT,
    small: HFONT,
    account_tx: Sender<Account>,
    account_rx: Receiver<Account>,
    pending: bool,
    notice: String,
    last: Instant,
    search: HWND,
    picker: picker::Picker,
    suggestions: completion::Suggestions,
    completion: completion::Completion,
    library: crate::library::Library,
    joining: bool,
    link_to: Option<usize>,
    tab_hover: tabs::Action,
    pointer: Option<(i32, i32)>,
    message_buttons: Vec<replies::Button>,
    contexts: Vec<replies::Context>,
    body_font: HFONT,
    title_font: HFONT,
    testing: bool,
    animating: bool,
}
impl App {
    unsafe fn update(&self) {
        InvalidateRect(self.hw, null(), 0);
    }
    unsafe fn say(&mut self, t: &str) {
        self.notice = t.into();
        self.last = Instant::now();
        self.update()
    }
    unsafe fn resize(&self, w: i32, h: i32) {
        MoveWindow(self.channel, 138, 51, (w - 277).max(30), 24, 1);
        composer::place(self.input, w, h);
        self.place_search(w, h);
        self.panel.resize(w, h);
    }
    unsafe fn zoom(&mut self, n: i32) {
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.glide = Glide::default()
        }
        self.size = n.clamp(10, 36);
        DeleteObject(self.normal);
        DeleteObject(self.bold);
        self.normal = face(self.size, false, self.prefs.font());
        self.bold = face(self.size, true, self.prefs.font());
        InvalidateRect(self.input, null(), 1);
        self.update()
    }
    unsafe fn select(&mut self, i: usize) {
        self.card = None;
        self.thread = None;
        self.hover_since = None;
        self.suggestions = Default::default();
        self.completion = Default::default();
        self.link_to = None;
        self.joining = false;
        ShowWindow(self.channel, SW_HIDE);
        self.picker.dirty = true;
        clear_preview(self.input);
        self.next_preview = Instant::now();
        self.selection = Selection::default();
        self.history.reset();
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.draft = read(self.input)
        }
        self.message_buttons.clear();
        self.contexts.clear();
        self.active = i;
        self.notice.clear();
        if let Some(r) = self.rooms.get_mut(i) {
            if r.scroll.automatic() {
                r.live();
            }
            r.glide = Glide::default();
            self.provider = r.site as usize;

            set(self.input, &r.draft);
            r.placeholder();
            InvalidateRect(self.input, null(), 1);
            set(self.channel, &r.name);
            if self.picker.open {
                self.filter_picker(None);
                SetFocus(self.search);
            } else {
                SetFocus(self.input);
            }
        } else {
            self.close_picker();
            set(self.input, "");
            self.start_join();
        }
        self.update()
    }
    unsafe fn join(&mut self) {
        let site = SITES[self.provider];
        let text = read(self.channel);
        if self.try_vod(&text) {
            return;
        }
        let Some(name) = site.parse(&text) else {
            self.say(if site == Site::YouTube {
                "Paste a YouTube live URL or video ID"
            } else {
                "Enter a channel name or URL"
            });
            return;
        };
        self.open_source(site, name)
    }
    unsafe fn close(&mut self, i: usize) {
        if i >= self.rooms.len() {
            return;
        }
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.draft = read(self.input)
        }
        self.remember_closed(i);
        let next =
            (self.active - usize::from(i < self.active)).min(self.rooms.len().saturating_sub(1));
        self.active = usize::MAX;
        self.select(next)
    }
    unsafe fn send(&mut self, keep: bool) {
        if self.replaying() {
            self.replay_control(None, self.width());
            return;
        }
        let Some(r) = self.rooms.get(self.active) else {
            self.join();
            return;
        };
        if GetWindowTextLengthW(self.input) == 0 {
            return;
        }
        if self.logins[r.site as usize].token.is_empty() {
            self.accounts();
            return;
        }
        if !(r.status.starts_with("Connected") || r.status.starts_with("Recent")) {
            self.say("Wait for a connection before sending");
            return;
        }
        let t = read(self.input);
        let t = t.trim();
        if t.is_empty() {
            return;
        }
        if t.starts_with('/') && self.handle_command(t) {
            return;
        }
        let r = &self.rooms[self.active];
        let mut msg = if let Some(reply) = &r.reply
            && !(r.site == Site::Twitch && t.starts_with('/'))
        {
            reply.outgoing(t)
        } else {
            Outgoing {
                text: t.to_owned(),
                parent: None,
            }
        };
        if msg.text.len() > 450 || msg.text.contains(['\r', '\n', '\0']) {
            self.say("Message too long • 450 bytes maximum");
            return;
        }
        if r.site == Site::Kick {
            msg.text = crate::kick_emotes::outbound(&msg.text, &r.icons)
        }
        if r.cmd.try_send(msg).is_ok() {
            for name in t.split_whitespace().take(25) {
                if let Some(e) = r.catalog.items.iter().find(|e| e.name == name) {
                    self.library.used(e);
                }
            }
            self.picker.dirty = true;
            self.history.remember(t);
            self.rooms[self.active].reply = None;
            self.update();
            if !keep {
                set(self.input, "")
            }
        } else {
            self.say("Unable to queue message")
        }
    }
    unsafe fn menu(&self, items: &[String], x: i32, y: i32) -> usize {
        let menu = CreatePopupMenu();
        for (i, item) in items.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, i + 1, wide(item).as_ptr());
        }
        let mut p = POINT { x, y };
        ClientToScreen(self.hw, &mut p);
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD, p.x, p.y, 0, self.hw, null());
        DestroyMenu(menu);
        choice as usize
    }
    unsafe fn accounts(&mut self) {
        self.open_panel(settings::Page::Accounts);
    }
    unsafe fn toggle_account(&mut self, i: usize) {
        if self.refreshing[i] {
            self.say("Restoring login…");
            return;
        }
        if !self.logins[i].token.is_empty() {
            if let Err(e) = auth::forget(SITES[i]) {
                self.say(e);
                return;
            }
            self.reconnect(i, Login::default());
            self.say("Signed out");
            return;
        }
        self.start_sign_in(i, false);
    }
    unsafe fn start_sign_in(&mut self, i: usize, moderation: bool) {
        if self.pending || self.refreshing[i] {
            self.say("Sign-in already in progress");
            return;
        }
        self.pending = true;
        self.say("Starting sign-in…");
        let tx = self.account_tx.clone();
        thread::spawn(move || {
            let res = auth::login(SITES[i], moderation, |s| {
                let _ = tx.send(Account::Notice(s));
            });
            let _ = tx.send(Account::Done(i, res));
        });
    }
    fn reconnect(&mut self, i: usize, login: Login) {
        self.logins[i] = login;
        for r in &mut self.rooms {
            if self.logins[i].token.is_empty() {
                r.restore_mix = false;
            }
            if r.site == SITES[i] {
                r.reconnect(self.logins[i].clone())
            } else if let Some(s) = r.linked.iter_mut().find(|s| s.site == SITES[i]) {
                s.reconnect(self.logins[i].clone())
            }
        }
    }
    fn session(&mut self, i: usize, old: Option<Login>) {
        self.refreshing[i] = true;
        let tx = self.account_tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Account::Session(i, auth::restore(SITES[i], old)));
        });
    }
    fn check(&mut self, manual: bool) {
        if self.checking {
            return;
        }
        self.checking = true;
        unsafe {
            self.update();
        }
        self.next_check = self.prefs.next_update_check(Instant::now(), false);
        let tx = self.account_tx.clone();
        let testing = self.testing;
        thread::spawn(move || {
            let result = crate::update::check();
            let stamp = settings::LastCheck::record(result.is_err(), testing);
            let _ = tx.send(Account::Checked(result, manual, stamp));
        });
    }
    fn workspace(&self) -> Vec<String> {
        let mut list = vec![format!("zoom={}", self.size)];
        for r in self.rooms.iter().filter(|r| r.replay.is_none()) {
            for (j, s) in r.sources().enumerate() {
                let prefix = if j == 0 { "" } else { "link-" };
                list.push(format!(
                    "{prefix}{}:{}",
                    format!("{:?}", s.site).to_lowercase(),
                    s.name
                ));
            }
            if r.combined || r.restore_mix {
                list.push("combine".into())
            }
        }
        let active = self
            .rooms
            .iter()
            .take(self.active)
            .filter(|r| r.replay.is_none())
            .count()
            .min(
                self.rooms
                    .iter()
                    .filter(|r| r.replay.is_none())
                    .count()
                    .saturating_sub(1),
            );
        list.push(format!("active={active}"));
        list
    }
    fn save_workspace(&self) -> Result<()> {
        std::fs::write(auth::dir().join("tabs.txt"), self.workspace().join("\n"))
            .map_err(|_| "Could not save tabs")
    }
    unsafe fn update_failed(&mut self, message: &'static str) {
        self.update_error = Some(message);
        self.say(message)
    }
    unsafe fn begin_update(&mut self) {
        if self.downloading || self.release.is_none() {
            return;
        }
        self.update_error = None;
        // Both update buttons use the same progress and error notices in chat.
        if self.panel.open {
            self.close_panel();
        }
        if self.pending || self.refreshing.contains(&true) {
            self.update_failed("Finish sign-in before updating");
            return;
        }
        if self.rooms.get(self.active).is_none() && !read(self.input).is_empty() {
            self.update_failed("Clear the unassigned draft before updating");
            return;
        }
        if let Some(r) = self.release.clone() {
            self.downloading = true;
            self.say("Downloading and checking update…");
            let tx = self.account_tx.clone();
            thread::spawn(move || {
                let _ = tx.send(Account::Downloaded(crate::update::download(&r)));
            });
        }
    }
    unsafe fn refresh_preview(&mut self, now: Instant) {
        self.next_preview = now + std::time::Duration::from_millis(120);
        let Some(room) = self.rooms.get_mut(self.active) else {
            clear_preview(self.input);
            return;
        };
        if !self.prefs.suggestions || GetWindowTextLengthW(self.input) != 0 {
            clear_preview(self.input);
            return;
        }
        let winner = room.trend(now);
        let dismissed = room
            .dismissed
            .as_ref()
            .is_some_and(|(name, _)| Some(name.as_str()) == winner);
        fade_preview(
            self.input,
            winner.filter(|_| !dismissed),
            now,
            self.prefs.suggestion_hold(),
        );
        if let Some((_, until)) = &mut room.dismissed {
            if dismissed {
                *until = now + DISMISS_HOLD;
            } else if now >= *until {
                room.dismissed = None;
            }
        }
    }
    unsafe fn accept_preview(&mut self) -> bool {
        if GetWindowTextLengthW(self.input) != 0 {
            return false;
        }
        let Some(text) = PREVIEW.with_borrow(|p| p.offered.clone().filter(|_| p.painted)) else {
            return false;
        };
        // Tab always takes the exact visible suggestion throughout the hold.
        let held = PREVIEW.with_borrow(|p| p.hold_until.is_some_and(|end| Instant::now() < end));
        clear_preview(self.input);
        if held && let Some(room) = self.rooms.get(self.active) {
            if let Some(entry) = room
                .catalog
                .items
                .iter()
                .filter(|e| e.name == text)
                .max_by_key(|e| (room.icons.get(&text) == Some(&e.url), e.channel))
            {
                self.library.picked(&[entry]);
                self.picker.dirty = true;
            }
            self.history.reset();
            // Use the picker’s native undoable insertion for emote codes.
            // Multi-word chat trends keep their original wording.
            if text.contains(char::is_whitespace) {
                SendMessageW(self.input, 0xc2, 1, wide(&text).as_ptr() as isize);
            } else {
                completion::insert(self.input, &text);
            }
            // The accepted trend is complete, not a new prefix to search.
            self.refresh_suggestions();
            self.suggestions.dismiss();
            self.update();
        }
        true
    }
    unsafe fn tick(&mut self) {
        if self.selection.anchor.is_some() {
            clear_preview(self.input);
        }
        if self.selection.anchor.is_some() {
            if GetCapture() == self.hw {
                return;
            }
            self.selection.anchor = None;
            self.update();
        }
        if !self.testing && Instant::now() >= self.next_prune {
            self.next_prune = Instant::now() + std::time::Duration::from_secs(3600);
            replay::cleanup();
        }
        if self.next_check.is_some_and(|due| Instant::now() >= due) {
            self.check(false)
        }
        if !self.downloading && !self.pending && Instant::now() >= self.next_refresh {
            self.next_refresh = Instant::now() + std::time::Duration::from_secs(60);
            for i in 0..3 {
                if !self.refreshing[i] && auth::due(&self.logins[i]) {
                    self.session(i, Some(self.logins[i].clone()))
                }
            }
        }
        let ready = self.cache.tick();
        if ready && self.inline_waiting {
            InvalidateRect(self.input, null(), 1);
        }
        let mut dirty = ready || self.animating;
        while let Ok(a) = self.account_rx.try_recv() {
            match a {
                Account::Checked(result, manual, stamp) => {
                    self.checking = false;
                    self.checked_this_session = true;
                    self.last_check = Some(stamp);
                    dirty = true;
                    match result {
                        Ok(Some(r)) => {
                            let number = r.number;
                            self.release = Some(r);
                            if manual {
                                self.say(&format!("Update 0.2.{number} available"))
                            }
                        }
                        Ok(None) => {
                            self.release = None;
                            if manual {
                                self.say("You have the latest build");
                            }
                        }
                        Err(_) if manual => self.say("Update check unavailable"),
                        _ => {}
                    }
                }
                Account::Downloaded(result) => {
                    self.downloading = false;
                    let result = result.and_then(|bytes| {
                        if self.pending || self.refreshing.contains(&true) {
                            return Err("Finish sign-in before updating");
                        }
                        if self.rooms.get(self.active).is_none() && !read(self.input).is_empty() {
                            return Err("Clear the unassigned draft before updating");
                        }
                        let args = if self.normal_launch {
                            self.save_workspace()?;
                            vec![]
                        } else {
                            self.workspace()
                        };
                        self.install_update(&bytes, args)
                    });
                    if let Err(e) = result {
                        self.update_failed(e)
                    } else {
                        self.normal_launch = false;
                        DestroyWindow(self.hw);
                        return;
                    }
                }
                Account::Session(i, result) => {
                    self.refreshing[i] = false;
                    match result {
                        Ok(l) => {
                            if let Err(e) = auth::save(SITES[i], &l) {
                                self.say(e)
                            }
                            self.reconnect(i, l);
                            dirty = true
                        }
                        Err(e) => self.say(e),
                    }
                }
                Account::Notice(t) => self.say(&t),
                Account::Done(i, result) => {
                    self.pending = false;
                    match result {
                        Ok(l) => {
                            let saved = auth::save(SITES[i], &l);
                            self.reconnect(i, l);
                            self.say(saved.err().unwrap_or("Signed in"))
                        }
                        Err(e) => self.say(e),
                    }
                }
            }
        }
        if !self.pending
            && !self.downloading
            && !self.notice.is_empty()
            && self.last.elapsed().as_secs() > 8
        {
            self.notice.clear();
            dirty = true
        }
        if let Some(card) = &mut self.card {
            dirty |= card.poll();
        }
        let settings_dirty = dirty;
        for (i, r) in self.rooms.iter_mut().enumerate() {
            let combined = r.combined;
            let revision = r.catalog.revision;
            dirty |= r.poll(
                !self.panel.open && self.active == i,
                self.testing,
                &self.logins,
            );
            if self.active == i
                && revision != r.catalog.revision
                && GetWindowTextLengthW(self.input) > 0
            {
                InvalidateRect(self.input, null(), 1);
            }
            if self.active == i && combined != r.combined {
                r.placeholder();
                self.selection = Selection::default();
                InvalidateRect(self.input, null(), 1);
            }
        }
        let mut cursor = POINT::default();
        if self.panel.open {
            if self.fast {
                self.fast = false;
                SetTimer(self.hw, 1, 65, None);
            }
            let next = (!self.testing
                && GetCursorPos(&mut cursor) != 0
                && WindowFromPoint(cursor) == self.hw
                && ScreenToClient(self.hw, &mut cursor) != 0)
                .then_some((cursor.x, cursor.y));
            let changed = next != self.pointer;
            self.pointer = next;
            if settings_dirty || changed || self.panel.clock_changed() {
                self.update();
            }
            return;
        }
        // Refresh animated artwork without repainting the native text beneath
        // it on every frame. The usual input paints handle edits and selection.
        if self.inline_animating && !self.joining && IsIconic(self.hw) == 0 {
            self.paint_inline();
        }
        let hover = !self.joining
            && !self.testing
            && GetCursorPos(&mut cursor) != 0
            && WindowFromPoint(cursor) == self.hw
            && ScreenToClient(self.hw, &mut cursor) != 0;
        let pointer = (hover
            && !chrome::over_preview(cursor.x, cursor.y)
            && cursor.y >= self.chat_top()
            && !self.picker.open)
            .then_some((cursor.x, cursor.y));
        dirty |= self.pointer != pointer;
        self.pointer = pointer;
        let hover = if hover {
            tabs::hover(self.width(), &self.rooms, self.active, cursor.x, cursor.y)
        } else {
            tabs::Action::None
        };
        dirty |= self.tab_hover != hover;
        self.tab_hover = hover;
        if self.picker.open {
            self.refresh_picker();
        }
        let now = Instant::now();
        let hovering = self.thread.is_none() && self.hover_pause(now);
        if let Some(room) = self.rooms.get_mut(self.active) {
            dirty |= room.pace(self.pacing.mode, hovering, now);
        }
        dirty |= self.refresh_suggestions();
        if now >= self.next_preview {
            self.refresh_preview(now)
        }
        let moving = self.rooms.get(self.active).is_some_and(|r| {
            r.scroll.moving() || r.glide.pending > 0 || r.glide.position(Instant::now()) > 0
        });
        dirty |= self.fast || moving;
        if self.fast != moving {
            self.fast = moving;
            SetTimer(self.hw, 1, if moving { 15 } else { 65 }, None);
        }
        if dirty {
            self.update()
        }
    }
    fn chat_top(&self) -> i32 {
        if self.joining {
            94
        } else if self.thread.is_some() {
            threads::TOP
        } else if self.replaying() {
            chrome::HEIGHT + 36
        } else {
            chrome::HEIGHT + 4
        }
    }
    unsafe fn width(&self) -> i32 {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        r.right
    }

    unsafe fn paint(&mut self, screen: HDC, w: i32, h: i32) {
        self.cache.begin_frame();
        if w <= 0 || h <= 0 {
            return;
        }
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let prev = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT as i32);
        SelectObject(dc, self.small);
        rect(dc, 0, 0, w, h, self.prefs.background());
        chrome::paint(
            dc,
            w,
            self.panel.open,
            self.release.is_some(),
            self.downloading,
        );
        if self.panel.open {
            self.paint_panel(dc, w, h);
            self.update_hint(dc, w, h, 94);
            BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
            SelectObject(dc, prev);
            DeleteObject(bmp);
            DeleteDC(dc);
            return;
        }
        SelectObject(dc, self.small);
        if self.joining {
            round(dc, 12, 42, 110, 39, 9, PANEL, 0x48484c);
            label(
                dc,
                12,
                42,
                110,
                39,
                &format!("{:?}  ▾", SITES[self.provider]),
                COLORS[self.provider],
                true,
            );
            round(dc, 128, 42, w - 254, 39, 9, FIELD, 0x535357);
            round(dc, w - 118, 42, 74, 39, 9, 0x412211, ACCENT);
            label(dc, w - 118, 42, 74, 39, "Join", 0xffbc90, true);
            glyph::close(dc, w - 22, 62, 8, WHITE);
        } else {
            tabs::paint(dc, w, &self.rooms, self.active, self.small, self.tab_hover);
        }
        let chat_top = self.chat_top();
        self.animating = false;
        let mut art_hint = None;
        self.selection.spans.clear();
        self.message_buttons.clear();
        self.contexts.clear();
        if let Some(r) = self.rooms.get_mut(self.active) {
            if !self.joining
                && let Some(replay) = &r.replay
            {
                replay.paint(dc, w);
            }
            let in_thread = self.thread.is_some();
            let thread_rows = self.thread.as_ref().map(|t| {
                let rows = t.filter(Room::timeline(
                    &r.held, &r.lines, &r.linked, r.combined, r.limit,
                ));
                SelectObject(dc, self.small);
                t.header(dc, w, &rows);
                rows
            });
            if !in_thread && r.visible_len() == 0 {
                label(dc, 16, h / 2 - 34, w - 32, 32, &r.status, WHITE, true);
                label(
                    dc,
                    16,
                    h / 2,
                    w - 32,
                    32,
                    if r.replay.is_some() {
                        "Paste a Twitch VOD link below or open a chat export"
                    } else {
                        "Waiting for chat messages"
                    },
                    MUTED,
                    true,
                )
            }
            let saved = SaveDC(dc);
            let edge = h - composer_height();
            let banner = if !in_thread && r.scroll.paused() {
                scroll::BANNER
            } else {
                0
            };
            IntersectClipRect(dc, 0, chat_top, w, edge);
            let mut bottom = edge - 5;
            if banner > 0
                && (r.scroll.target.is_some()
                    || r.visible_len().saturating_sub(r.scroll.offset as usize) <= 1)
            {
                bottom -= banner;
            }
            let mut rows = Vec::new();
            let mut added = 0;
            let cap = (self.size + 15) * 4;
            let emote_h = self.prefs.emote_height(self.size);
            let badge_size = self.prefs.badge_size(self.size);
            // Keep ordinary single-source frames allocation-free for the timeline.
            let picked = self.selection.range.and_then(|range| match range {
                Range(Point(id, 1), Point(end, usize::MAX)) if id == end => Some(id),
                _ => None,
            });
            let mixed = (!in_thread && r.combined)
                .then(|| Room::timeline(&r.held, &r.lines, &r.linked, true, r.limit));
            let single = (!in_thread && !r.combined)
                .then(|| r.held.iter().chain(&r.lines).filter(|l| !l.collapsed))
                .into_iter()
                .flatten();
            let mut cursor = chat_top + 6 - self.thread.as_ref().map_or(0, |t| t.scroll);
            for l in single
                .chain(mixed.into_iter().flatten())
                .rev()
                .skip(if in_thread {
                    0
                } else {
                    r.scroll.offset as usize
                })
                .chain(thread_rows.into_iter().flatten())
            {
                let source = l.origin.unwrap_or(r.site);
                let source_room = r.source(source).unwrap();
                let icons = &source_room.icons;
                let personal = !l.timed_out
                    && self.prefs.highlights
                    && replies::personal(l, &self.logins[source as usize]);
                let lineh = self.size + self.prefs.spacing();
                let mut spans = Vec::new();
                let count = if self.prefs.badges {
                    source_room.badges.list(l).count()
                } else {
                    0
                };
                let fallback = self.prefs.badges && count == 0 && (l.moderator || l.subscriber);
                // Only the first line needs room for badges, even when the text wraps.
                let slots = if fallback { 1 } else { count as i32 };
                let first = if slots > 0 {
                    lineh.max(badge_size)
                } else {
                    lineh
                };
                let mut layout = vec![(0, first)];
                let mut x = 14 + slots * (badge_size + 3);
                if r.combined {
                    x += self.size + 5;
                }
                let mut row = 0;
                let mut name = l.name.clone();
                if !name.is_empty() {
                    name.push(':')
                }
                let emoji_size = (self.size * 4 / 3).clamp(16, 48);
                let mut add = |word: &str, bold: bool, index: usize, emoji: bool, gap: bool| {
                    if gap {
                        x += self.size / 3;
                    }
                    let tagged = !bold && replies::mention(word).is_some();
                    let url = if emoji || bold || tagged || l.name.is_empty() || !self.prefs.emotes
                    {
                        None
                    } else {
                        l.icons.get(word).or_else(|| icons.get(word))
                    };
                    let img = url.and_then(|u| self.cache.get(u));
                    let width = if emoji {
                        emoji_size
                    } else if let Some(b) = img.as_ref() {
                        ((emote_h * b.w + b.h / 2) / b.h.max(1)).max(1)
                    } else {
                        let mut extent = SIZE::default();
                        let chars = wide(word);
                        SelectObject(
                            dc,
                            if bold || tagged {
                                self.bold
                            } else {
                                self.normal
                            },
                        );
                        GetTextExtentPoint32W(
                            dc,
                            chars.as_ptr(),
                            chars.len() as i32 - 1,
                            &mut extent,
                        );
                        extent.cx
                    }
                    .min(w - 28);
                    let right_margin =
                        if row == 0 && picked == Some(l.seq) && self.selection.anchor.is_none() {
                            76
                        } else {
                            12
                        };
                    if x + width > w - right_margin && x > 14 {
                        x = 14;
                        let (top, h) = layout[row];
                        layout.push((top + h, lineh));
                        row += 1
                    }
                    if emoji {
                        layout[row].1 = layout[row].1.max(emoji_size);
                    }
                    if img.is_some() {
                        layout[row].1 = layout[row].1.max(emote_h + 1);
                    }
                    spans.push((
                        index,
                        emoji,
                        x,
                        row,
                        width,
                        word.to_string(),
                        bold,
                        tagged,
                        if img.is_some() { url.cloned() } else { None },
                    ));
                    x += width;
                };
                if !name.is_empty() {
                    add(&name, true, 0, false, false)
                }
                for (index, word) in l.text.split_whitespace().take(500).enumerate() {
                    let mut gap = !name.is_empty() || index > 0;
                    if word.is_ascii() || l.icons.contains_key(word) || icons.contains_key(word) {
                        add(word, false, index + 1, false, gap);
                    } else {
                        emoji::runs(word, |part, emoji| {
                            add(part, false, index + 1, emoji, gap);
                            gap = false;
                        });
                    }
                }
                let context =
                    l.parent.is_some() && !self.thread.as_ref().is_some_and(|t| t.direct(l));
                let height = layout[row].0 + layout[row].1 + 6 + if context { 23 } else { 0 };
                if in_thread {
                    if cursor + height > chat_top {
                        rows.push((l, cursor, height, spans, personal, fallback, layout));
                    }
                    cursor += height;
                    if cursor > edge {
                        break;
                    }
                    continue;
                }
                if rows.len() < r.glide.pending {
                    added += height
                }
                if rows.is_empty() {
                    // Interpolate in pixels using the wrapping and emotes of the entering row.
                    bottom += (height as f32 * r.scroll.offset.fract()).round() as i32;
                }
                bottom -= height;
                rows.push((l, bottom, height, spans, personal, fallback, layout));
                if bottom + cap < chat_top {
                    break;
                }
            }
            let now = Instant::now();
            if let Some(t) = &mut self.thread {
                t.more = cursor > edge;
                if !t.more && t.scroll > 0 && cursor < edge {
                    t.scroll = (t.scroll - (edge - cursor)).max(0);
                    self.animating = true;
                }
                r.glide = Glide::default();
            }
            if r.glide.pending > 0 {
                r.glide.push(added, cap, now)
            }
            if self.selection.anchor.is_none() {
                self.frozen_shift = r.glide.position(now)
            }
            let shift = if in_thread { 0 } else { self.frozen_shift };
            for (l, base, height, spans, personal, fallback, layout) in rows {
                let lineh = layout[0].1;
                let bottom = base + shift;
                if bottom >= edge {
                    continue;
                }
                let selected = picked == Some(l.seq);
                if (!in_thread && r.scroll.target == Some(l.seq))
                    || self.thread.as_ref().is_some_and(|t| t.original(l))
                {
                    rect(dc, 0, bottom, w, height, 0x243244);
                    rect(dc, 4, bottom, 3, height, 0x8fc7ff);
                } else if selected {
                    rect(
                        dc,
                        0,
                        bottom,
                        w,
                        height,
                        if personal { 0x233754 } else { 0x22242b },
                    );
                } else if personal {
                    rect(dc, 0, bottom, w, height, 0x192338);
                }
                if personal {
                    rect(dc, 4, bottom, 3, height, 0x76b9ff);
                }
                let row_top = bottom;
                let row_height = height;
                let (bottom, height) =
                    if l.parent.is_some() && !self.thread.as_ref().is_some_and(|t| t.direct(l)) {
                        let context = replies::Context {
                            seq: l.seq,
                            top: bottom,
                            height: 23,
                            thread_button: !in_thread,
                        };
                        let hot = self.pointer.is_some_and(|(x, y)| context.hit(x, y));
                        SelectObject(dc, self.body_font);
                        context.draw(dc, w, l, r.source(l.origin.unwrap_or(r.site)).unwrap(), hot);
                        self.contexts.push(context);
                        (bottom + 23, height - 23)
                    } else {
                        (bottom, height)
                    };
                let mut bx = 14;
                if r.combined {
                    glyph::platform(
                        dc,
                        bx + self.size / 2,
                        bottom + 3 + lineh / 2,
                        (self.size * 2 / 5).max(5),
                        l.origin.unwrap_or(r.site),
                    );
                    bx += self.size + 5;
                }
                let badge = badge_size / 2;
                let badge_x = bx + badge;
                if fallback && l.moderator {
                    glyph::sword(dc, badge_x, bottom + 3 + lineh / 2, badge, 0x64e680)
                } else if fallback && l.subscriber {
                    glyph::star(dc, badge_x, bottom + 3 + lineh / 2, badge, 0xd09cff, true)
                }
                if self.prefs.badges && !fallback && bottom + lineh + 3 >= chat_top {
                    let source = r.source(l.origin.unwrap_or(r.site)).unwrap();
                    let size = badge_size;
                    let by = bottom + 3 + (lineh - size) / 2;
                    for item in source.badges.list(l) {
                        if let Some(b) = self.cache.get(&item.url) {
                            self.animating |= b.animated();
                            // FrankerFaceZ supplies transparent artwork for the role tile.
                            if item
                                .url
                                .starts_with("https://cdn.frankerfacez.com/room-badge/")
                            {
                                let bg = if item.title == "Moderator" {
                                    0x00ad03
                                } else {
                                    0xe005b9
                                };
                                rect(dc, bx, by, size, size, bg);
                            }
                            icon(dc, b, bx, by, size, size);
                        } else {
                            glyph::star(dc, bx + size / 2, by + size / 2, badge, MUTED, false);
                        }
                        if let Some((px, py)) = self.pointer
                            && (bx..bx + size).contains(&px)
                            && (by..by + size).contains(&py)
                            && py < edge - banner
                        {
                            art_hint = Some((bx, by, size, item.title.clone()));
                        }
                        bx += size + 3;
                    }
                }
                for (index, emoji, x, row, width, word, bold, tagged, url) in spans {
                    let (offset, lineh) = layout[row];
                    let y = bottom + 3 + offset;
                    if y + lineh < chat_top || y >= edge {
                        continue;
                    }
                    let point = Point(l.seq, index);
                    self.selection.spans.push(Span {
                        point,
                        left: x,
                        right: x + width,
                        top: y - if row == 0 { 3 } else { 0 },
                        height: lineh
                            + if row == 0 { 3 } else { 0 }
                            + if y + lineh + 3 == bottom + height {
                                3
                            } else {
                                0
                            },
                    });
                    if !selected
                        && self
                            .selection
                            .range
                            .is_some_and(|range| range.contains(point))
                    {
                        let gap = self.size / 3;
                        rect(dc, x - gap / 2, y, width + gap, lineh, 0x2d4461);
                    }
                    if emoji
                        && self
                            .emoji
                            .draw(dc, &word, x, y + (lineh - width) / 2, width)
                    {
                        continue;
                    }
                    if let Some(url) = url
                        && let Some(Some(b)) = self.cache.map.get_mut(&url)
                    {
                        if b.deferred
                            && !b.animated()
                            && self.cache.chat_retry.is_none()
                            && !self.picker.open
                        {
                            self.cache.chat_retry = Some(url.clone());
                        }
                        self.animating |= b.animated() && y + lineh >= chat_top;
                        let height = ((width * b.h + b.w / 2) / b.w.max(1)).clamp(1, emote_h);
                        let top = y + (lineh - height) / 2;
                        if let Some((px, py)) = self.pointer
                            && (x..x + width).contains(&px)
                            && (top..top + height).contains(&py)
                            && py < edge - banner
                            && self.selection.anchor.is_none()
                        {
                            // Use the original token, including channel aliases and case.
                            art_hint = Some((x, top, height, word));
                        }
                        blend_pixels(
                            dc,
                            b.chat_pixels(width, height),
                            (width, height),
                            x,
                            top,
                            width,
                            height,
                        );
                        continue;
                    }
                    SelectObject(
                        dc,
                        if bold || tagged {
                            self.bold
                        } else {
                            self.normal
                        },
                    );
                    let c = if l.timed_out {
                        0xb1b3bc
                    } else if bold {
                        replies::name_color(l)
                    } else if tagged {
                        let fallback = if personal { 0x9cd6ff } else { 0xa7bfff };
                        r.source(l.origin.unwrap_or(r.site))
                            .and_then(|source| replies::mention_color(source, &word))
                            .unwrap_or(fallback)
                    } else if l.name.is_empty() {
                        MUTED
                    } else {
                        WHITE
                    };
                    label(dc, x, y, width + 2, lineh, &word, c, false);
                }
                if l.timed_out {
                    scroll::tint(dc, row_top, w, row_height, self.prefs.background(), 95);
                }
                if selected && self.selection.anchor.is_none() && !self.picker.open {
                    let radius = ((lineh + 5) / 2).min(14);
                    let cy = bottom + (lineh + 6) / 2;
                    if cy - radius >= chat_top && cy + radius <= edge - banner {
                        for (action, x) in [
                            (replies::Action::Reply, w - 56),
                            (replies::Action::Copy, w - 25),
                        ] {
                            if action == replies::Action::Reply
                                && (r.replay.is_some() || l.name.is_empty() || l.local_echo)
                            {
                                continue;
                            }
                            let b = replies::Button {
                                seq: l.seq,
                                x,
                                y: cy,
                                radius,
                                action,
                            };
                            let hot = self.pointer.is_some_and(|(x, y)| b.hit(x, y));
                            let active = action == replies::Action::Reply
                                && r.reply.as_ref().is_some_and(|reply| reply.seq == l.seq);
                            let fill = if hot {
                                0x424854
                            } else if active {
                                0x315684
                            } else {
                                0x30333c
                            };
                            round(
                                dc,
                                x - radius,
                                cy - radius,
                                radius * 2,
                                radius * 2,
                                7,
                                fill,
                                fill,
                            );
                            let draw = match action {
                                replies::Action::Reply => glyph::reply,
                                replies::Action::Copy => glyph::copy,
                            };
                            draw(dc, x, cy, 10, if hot || active { WHITE } else { 0xd5dce8 });
                            self.message_buttons.push(b);
                        }
                    }
                }
                if !in_thread && bottom < chat_top {
                    break;
                }
            }
            RestoreDC(dc, saved);
            if banner > 0 && !self.picker.open {
                let top = edge - banner;
                let hot = self.pointer.is_some_and(|(_, y)| (top..edge).contains(&y));
                scroll::shade(dc, top, w, hot);
                rect(dc, 0, top, w, 1, 0x303036);
                SelectObject(dc, self.body_font);
                label(dc, 0, top, w, banner, "More messages below", WHITE, true);
            }
        } else {
            SelectObject(dc, self.bold);
            label(dc, 12, h / 2 - 64, w - 24, 48, "Rusterino", ACCENT, true);
            SelectObject(dc, self.small);
            label(
                dc,
                10,
                h / 2 - 12,
                w - 20,
                28,
                "Enter a channel, Twitch VOD link or YouTube live URL.",
                WHITE,
                true,
            );
            label(
                dc,
                10,
                h / 2 + 18,
                w - 20,
                28,
                "Ctrl + T   New channel      Ctrl + O   VOD replay      Ctrl + wheel   Zoom",
                MUTED,
                true,
            );
        }
        SelectObject(dc, self.small);
        let notice = &self.notice;
        if !notice.is_empty() && !self.picker.open {
            let h = if self.thread.is_none()
                && self
                    .rooms
                    .get(self.active)
                    .is_some_and(|r| r.scroll.paused())
            {
                h - scroll::BANNER
            } else {
                h
            };
            round(
                dc,
                12,
                h - composer_height() - 35,
                w - 24,
                30,
                7,
                0x232326,
                0x47474b,
            );
            label(
                dc,
                22,
                h - composer_height() - 35,
                w - 44,
                30,
                notice,
                0xffc094,
                false,
            );
        }
        let top = h - composer_height();
        rect(dc, 0, top, w, composer_height(), FIELD);
        rect(dc, 0, top, w, 1, 0x353538);
        if self.replaying() {
            label(
                dc,
                w - EMOTE_BUTTON_WIDTH,
                top,
                EMOTE_BUTTON_WIDTH,
                composer_height(),
                "Go",
                ACCENT,
                true,
            )
        } else {
            glyph::smile(
                dc,
                w - EMOTE_BUTTON_WIDTH / 2,
                h - 17,
                10,
                if self.picker.open { ACCENT } else { WHITE },
            );
        }

        if self.picker.open {
            self.draw_picker(dc, w, h);
        } else if self.can_suggest() {
            self.draw_suggestions(dc, w, h);
        }
        if let Some((bx, by, size, title)) = art_hint
            && !self.suggestions.visible()
            && self.card.is_none()
            && !self.picker.open
        {
            SelectObject(dc, self.small);
            let mut extent = SIZE::default();
            GetTextExtentPoint32W(
                dc,
                wide(&title).as_ptr(),
                title.encode_utf16().count() as i32,
                &mut extent,
            );
            let width = (extent.cx + 24).min(w - 16);
            let x = bx.clamp(8, (w - width - 8).max(8));
            let y = if by >= 132 { by - 36 } else { by + size + 5 };
            round(dc, x, y, width, 31, 7, 0x25262d, 0x50515d);
            label(dc, x + 8, y, width - 16, 31, &title, WHITE, true);
        }
        if self.card.is_some() {
            self.draw_profile(dc, w, h);
        } else if self.tab_hover == tabs::Action::Select(self.active) && !self.joining {
            tabs::details(dc, w, &self.rooms, self.active)
        }
        self.cache.dispatch();
        self.update_hint(dc, w, h, chat_top);
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, prev);
        DeleteObject(bmp);
        DeleteDC(dc);
    }
    unsafe fn tab_click(&mut self, w: i32, x: i32) {
        match tabs::hit(w, &self.rooms, self.active, x) {
            tabs::Action::Select(i) => self.select(i),
            tabs::Action::Add => self.start_join(),
            tabs::Action::More => {
                let items = self
                    .rooms
                    .iter()
                    .map(|r| format!("{:?} • {}", r.site, r.name))
                    .collect::<Vec<_>>();
                let n = self.menu(&items, x, chrome::HEIGHT);
                if n > 0 {
                    self.select(n - 1)
                }
            }
            _ => {}
        }
    }
    unsafe fn click(&mut self, x: i32, y: i32) {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        let (w, h) = (r.right, r.bottom);
        if self.suggestion_click(x, y, w, h) {
            return;
        }
        if y < chrome::HEIGHT {
            match chrome::click(self.hw, x, y, self.release.is_some()) {
                1 => {
                    if self.panel.open {
                        self.close_panel()
                    } else {
                        self.open_panel(settings::Page::Appearance)
                    }
                }
                2 => self.begin_update(),
                _ if !self.panel.open && !self.joining && self.card.is_none() => {
                    self.tab_click(w, x)
                }
                _ => {}
            }
            return;
        }
        if self.panel.open {
            self.panel_click(x, y, w, h);
            return;
        }
        if self.card.is_some() {
            self.profile_click(x, y, w, h);
            return;
        }
        if y < self.chat_top() {
            if self.replaying() && !self.joining {
                self.replay_control(Some(x), w);
                return;
            }
            if self.thread.is_some() {
                self.set_thread(None);
                return;
            }
            if self.joining {
                if x < 126 {
                    let mut choices = vec!["Twitch".into(), "Kick".into(), "YouTube".into()];
                    if self.link_to.is_none() {
                        choices.push("Open replay file…".into())
                    }
                    let n = self.menu(&choices, 12, 82);
                    if n == 4 {
                        self.open_replay();
                        return;
                    }
                    if n > 0 {
                        self.provider = n - 1;
                        SetFocus(self.channel);
                        self.update()
                    }
                } else if x >= w - 44 {
                    self.cancel_join()
                } else if x >= w - 123 {
                    self.join()
                }
            }
            return;
        }

        if y >= h - composer_height() {
            if x >= w - EMOTE_BUTTON_WIDTH {
                if self.replaying() {
                    self.replay_control(None, w);
                    return;
                }
                if self.picker.open {
                    self.close_picker()
                } else {
                    self.open_picker()
                }
            } else {
                self.close_picker();
                SetFocus(self.input);
            }
            return;
        }
        if self.picker.open {
            if !self.picker_click(x, y, false) {
                self.close_picker()
            }
            return;
        }
        let paused = self.thread.is_none()
            && self
                .rooms
                .get(self.active)
                .is_some_and(|r| r.scroll.paused());
        if paused && y >= h - composer_height() - scroll::BANNER {
            self.resume_live();
            return;
        }
        let notice_top = h - composer_height() - 36 - if paused { scroll::BANNER } else { 0 };
        if y >= notice_top && !self.notice.is_empty() {
            self.notice.clear();
            self.update();
            return;
        }
        if let Some(context) = self.contexts.iter().find(|c| c.hit(x, y)) {
            if context.thread_button && x >= w - 80 {
                self.open_thread(context.seq);
                return;
            }
            if self.rooms[self.active].jump_to_parent(context.seq) {
                self.thread = None;
                self.selection = Selection::default();
                self.notice.clear();
                self.hover_since = None;
                self.update();
            } else {
                self.say("Original message unavailable in this chat history");
            }
            return;
        }
        if let Some(b) = self.message_buttons.iter().find(|b| b.hit(x, y)) {
            match b.action {
                replies::Action::Reply => self.start_reply(b.seq),
                replies::Action::Copy => self.copy_chat(),
            }
            return;
        }
        {
            self.notice.clear();
            self.selection.text.clear();
            self.selection.range = None;
            if let Some(point) = self.selection.hit(x, y) {
                if point.1 == 0
                    && self
                        .selection
                        .spans
                        .iter()
                        .any(|s| s.point == point && (s.left..s.right).contains(&x))
                    && self.show_profile(point.0, x, y)
                {
                    return;
                }
                SetFocus(self.hw);
                self.selection.anchor = Some((point, x, y));
                self.selection.range = Some(Range::message(point.0));
                if !self.testing {
                    SetCapture(self.hw);
                }
            }
            self.update();
        }
    }
    unsafe fn start_join(&mut self) {
        self.card = None;
        self.thread = None;
        self.close_picker();
        self.link_to = None;
        self.joining = true;
        set(self.channel, "");
        ShowWindow(self.channel, SW_SHOW);
        SetFocus(self.channel);
        self.update()
    }
    unsafe fn cancel_join(&mut self) {
        self.link_to = None;
        self.joining = false;
        ShowWindow(self.channel, SW_HIDE);
        SetFocus(self.input);
        self.update()
    }
    unsafe fn secondary(&mut self, x: i32, y: i32, middle: bool) {
        if y < chrome::HEIGHT && !self.joining {
            let action = tabs::hit(self.width(), &self.rooms, self.active, x);
            if let tabs::Action::Select(i) = action {
                if middle {
                    self.close(i)
                } else {
                    if self.rooms[i].replay.is_some() {
                        if self.menu(&["Close replay".into()], x, y) == 1 {
                            self.close(i)
                        }
                    } else {
                        self.tab_menu(i, x, y)
                    }
                }
            }
        } else if self.picker.open {
            self.picker_click(x, y, true);
        } else if !middle {
            self.context(x, y)
        }
    }
    unsafe fn resume_live(&mut self) {
        self.hover_since = None;
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.scroll.resume(Instant::now());
            SetTimer(self.hw, 1, 15, None);
            self.fast = true;
            self.update();
        }
    }
    unsafe fn scroll(&mut self, d: i32) {
        self.hover_since = None;
        clear_preview(self.input);
        if self.selection.anchor.is_some() {
            return;
        }
        if let Some(r) = self.rooms.get_mut(self.active) {
            if let Some(t) = &mut self.thread {
                if d > 0 || t.more {
                    t.scroll = (t.scroll - d * 24).max(0);
                }
            } else {
                r.scroll_by(d, Instant::now());
            }
            self.update()
        }
    }
    unsafe fn finish_selection(&mut self, x: i32, y: i32) {
        if self.selection.anchor.is_none() {
            return;
        }
        self.selection.drag(x, y);
        self.selection.anchor = None;
        if GetCapture() == self.hw {
            ReleaseCapture();
        }
        if let Some(range) = self.selection.range
            && let Some(room) = self.rooms.get(self.active)
        {
            self.selection.text = range.text(
                self.thread
                    .as_ref()
                    .map_or_else(|| room.visible(), |t| t.rows(room)),
            );
            self.history.remember(&self.selection.text);
        }
        self.update();
    }
    unsafe fn copy_chat(&mut self) {
        if self.selection.text.is_empty() {
            return;
        }
        if selection::copy(self.hw, &self.selection.text) {
            self.history.remember(&self.selection.text);
            self.say("Copied   •   ↑ ↓  Recall messages")
        } else {
            self.say("Clipboard busy • try Ctrl+C again")
        }
    }
    unsafe fn context(&mut self, x: i32, y: i32) {
        let mut bounds = RECT::default();
        GetClientRect(self.hw, &mut bounds);
        if !(self.chat_top()..bounds.bottom - composer_height()).contains(&y) {
            return;
        }
        if self.thread.is_none()
            && self
                .rooms
                .get(self.active)
                .is_some_and(|r| r.scroll.paused())
            && y >= bounds.bottom - composer_height() - scroll::BANNER
        {
            return;
        }
        let Some(p) = self.selection.hit(x, y) else {
            return;
        };
        let Some(r) = self.rooms.get(self.active) else {
            return;
        };
        let body = Range::message(p.0).text(r.visible());
        let full = Range(Point(p.0, 0), Point(p.0, usize::MAX)).text(r.visible());
        if r.replay.is_some() {
            match self.menu(&["Copy message".into(), "Copy with username".into()], x, y) {
                1 => {
                    selection::copy(self.hw, &body);
                }
                2 => {
                    selection::copy(self.hw, &full);
                }
                _ => {}
            }
            return;
        }
        let mut items = vec![
            "Copy message".into(),
            "Copy with username".into(),
            "Insert into draft".into(),
        ];
        if self.selection.range.is_some_and(|a| a.contains(p)) && !self.selection.text.is_empty() {
            items.push("Copy selection".into())
        }
        let view_thread = self.thread.is_none() && threads::View::new(r, p.0).is_some();
        let thread_choice = items.len() + 1;
        if view_thread {
            items.push("View thread".into());
        }
        let spam = r.spam_action(p.0);
        if let Some(action) = &spam {
            items.push(action.label());
        }
        let choice = self.menu(&items, x, y);
        if view_thread && choice == thread_choice {
            self.open_thread(p.0);
            return;
        }
        if choice == items.len()
            && let Some(action) = spam
        {
            self.rooms[self.active].toggle_spam(action);
            self.selection = Selection::default();
            self.message_buttons.clear();
            self.contexts.clear();
            self.update();
            return;
        }
        match choice {
            1 => {
                self.selection.text = body;
                self.selection.range = Some(Range::message(p.0))
            }
            2 => {
                self.selection.text = full;
                self.selection.range = Some(Range(Point(p.0, 0), Point(p.0, usize::MAX)))
            }
            3 => {
                let body = body.replace(['\r', '\n'], " ");
                if body.encode_utf16().count() + read(self.input).encode_utf16().count() > 900 {
                    self.say("Too long to insert");
                    return;
                }
                self.learn_paste(&body);
                self.history.remember(&body);
                SetFocus(self.input);
                SendMessageW(self.input, 0xc2, 1, wide(&body).as_ptr() as isize);
                return;
            }
            4 => {}
            _ => return,
        }
        SetFocus(self.hw);
        self.copy_chat()
    }
    unsafe fn recall(&mut self, older: bool) -> bool {
        let Some(text) = self.history.recall(older, read(self.input)) else {
            return false;
        };
        SetFocus(self.input);
        set(self.input, &text);
        SendMessageW(self.input, 0xb1, text.encode_utf16().count(), -1);
        self.notice.clear();
        self.update();
        true
    }
    unsafe fn key(&mut self, k: u32) -> bool {
        // The updater's hidden self-test synthesizes unmodified keys. Holding
        // Shift in another window must not turn its End into Shift+End.
        let ctrl = !self.testing && GetKeyState(VK_CONTROL as i32) < 0;
        let shift = !self.testing && GetKeyState(VK_SHIFT as i32) < 0;
        self.key_with_modifiers(k, ctrl, shift)
    }
    unsafe fn key_with_modifiers(&mut self, k: u32, ctrl: bool, shift: bool) -> bool {
        let focus = GetFocus();
        if self.card.is_some() && self.profile_key(k) {
            return true;
        }
        if ctrl && k == 188 {
            if self.panel.open {
                self.close_panel()
            } else {
                self.open_panel(settings::Page::Appearance)
            }
            return true;
        }
        if self.panel.open {
            return self.panel_key(k, ctrl);
        }
        if ctrl && k == 79 {
            self.close_picker();
            self.open_replay();
            return true;
        }
        if ctrl
            && !focus.is_null()
            && [self.input, self.channel, self.search].contains(&focus)
            && completion::shortcut(focus, k)
        {
            return true;
        }
        if self.picker.open && (!ctrl || k == 27) {
            if focus == self.search || k == 27 {
                return self.picker_key(k);
            }
        }
        if !ctrl && matches!(k, 37 | 39) && focus == self.input && self.arrow_inline(k == 39, shift)
        {
            return true;
        }
        if !ctrl && k == 8 && focus == self.input && self.backspace_inline() {
            return true;
        }
        if !ctrl && !shift && matches!(k, 9 | 27 | 38 | 40) && self.suggestion_key(k) {
            return true;
        }
        if self.joining && k == 27 {
            self.cancel_join();
            return true;
        }
        if k == 27 && self.thread.is_some() {
            self.set_thread(None);
            return true;
        }
        if k == 27 && self.cancel_reply() {
            return true;
        }
        if self.replaying()
            && !self.joining
            && (matches!(k, 38 | 40 | 9) && !ctrl || ctrl && matches!(k, 38 | 40 | 69))
        {
            return false;
        }
        if ctrl && k == 69 {
            if self.picker.open {
                self.close_picker()
            } else {
                self.open_picker()
            }
            return true;
        }
        match (ctrl, k) {
            (false, 27) if focus == self.input && PREVIEW.with_borrow(|p| p.painted) => {
                if let Some(room) = self.rooms.get_mut(self.active) {
                    room.dismissed = PREVIEW.with_borrow(|p| {
                        p.offered
                            .clone()
                            .map(|name| (name, Instant::now() + DISMISS_HOLD))
                    })
                }
                clear_preview(self.input);
            }
            (_, 27) if self.selection.range.is_some() => {
                if self.selection.anchor.take().is_some() {
                    ReleaseCapture();
                }
                self.selection.range = None;
                self.selection.text.clear();
                self.notice.clear();
                SetFocus(self.input);
                self.update();
            }
            (true, 67) if focus == self.hw => self.copy_chat(),
            (true, 86) if focus == self.hw => {
                SetFocus(self.input);
                SendMessageW(self.input, WM_PASTE, 0, 0);
            }
            (true, 38 | 40) if focus == self.input && !self.picker.open => self.step_reply(k == 38),
            (false, 38 | 40) if (focus == self.input || focus == self.hw) && !shift => {
                return self.recall(k == 38);
            }
            (_, 13) if focus == self.hw => {
                SetFocus(self.input);
            }
            (_, 13) => {
                if GetFocus() == self.channel {
                    self.join()
                } else {
                    self.send(ctrl && focus == self.input)
                }
            }
            (true, 187 | 107) => self.zoom(self.size + 1),
            (true, 189 | 109) => self.zoom(self.size - 1),
            (true, 48 | 96) => self.zoom(16),
            (true, 84) if shift => self.reopen_closed(),
            (true, 84 | 76) => self.start_join(),
            (true, 87) => self.close(self.active),
            (true, 9) if !self.rooms.is_empty() => {
                self.select((self.active + 1) % self.rooms.len())
            }
            (false, 9) => {
                if focus == self.input && !shift && self.accept_preview() {
                    return true;
                }
                if focus == self.input && GetWindowTextLengthW(self.input) > 0 {
                    self.complete_emote(shift);
                } else {
                    SetFocus(self.input);
                }
            }
            (_, 33) => self.scroll(10),
            (_, 34) => self.scroll(-10),
            (_, 35)
                if focus == self.channel
                    || focus == self.search
                    || (focus == self.input && (GetWindowTextLengthW(self.input) > 0 || shift)) =>
            {
                return false;
            }
            (_, 35) if self.thread.is_some() => return false,
            (_, 35)
                if self
                    .rooms
                    .get(self.active)
                    .is_some_and(|r| r.scroll.paused() || r.scroll.automatic()) =>
            {
                self.resume_live()
            }
            _ => return false,
        }
        true
    }
}

unsafe extern "system" fn proc(hw: HWND, m: u32, w: usize, l: isize) -> isize {
    if let Some(result) = chrome::message(hw, m, w, l) {
        return result;
    }
    match m {
        WM_ERASEBKGND => return 1,
        WM_COMMAND if w >> 16 == 0x300 && l != 0 => {
            // A native edit may repaint only the characters that changed.
            // Clear the entire ghost, including its Tab hint, on the first edit.
            if GetDlgCtrlID(l as HWND) == 102 {
                InvalidateRect(hw, null(), 0);
            }
            if GetDlgCtrlID(l as HWND) == 101 {
                clear_preview(l as HWND)
            }
            InvalidateRect(l as HWND, null(), 1);
        }
        WM_CTLCOLOREDIT => {
            let dc = w as HDC;
            SetBkColor(dc, rgb(FIELD));
            SetTextColor(dc, rgb(WHITE));
            SetDCBrushColor(dc, rgb(FIELD));
            return GetStockObject(DC_BRUSH) as isize;
        }
        WM_GETMINMAXINFO => {
            (*(l as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 480, y: 320 };
            return 0;
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        WM_SIZE | WM_PAINT => {
            let ptr = GetWindowLongPtrW(hw, GWLP_USERDATA) as *mut App;
            if !ptr.is_null() {
                let mut r = RECT::default();
                GetClientRect(hw, &mut r);
                if m == WM_SIZE {
                    (*ptr).resize(r.right, r.bottom);
                    InvalidateRect(hw, null(), 0);
                } else {
                    let mut ps = PAINTSTRUCT::default();
                    let dc = BeginPaint(hw, &mut ps);
                    (*ptr).paint(dc, r.right, r.bottom);
                    EndPaint(hw, &ps);
                }
                return 0;
            }
        }
        _ => {}
    }
    DefWindowProcW(hw, m, w, l)
}
pub unsafe fn run() {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let draft_id = update_drafts::take_id(&mut args);
    let testing = args.iter().any(|a| a == "--self-test");
    let instance = GetModuleHandleW(null());
    let class = wide("RusterinoDesktop");
    // Resource 1 is also the first icon Explorer extracts from the executable.
    // Both class icons live for the entire lifetime of this single-window app.
    let load_icon = |cx, cy| {
        LoadImageW(
            instance,
            1usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(cx),
            GetSystemMetrics(cy),
            0,
        )
    };
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        hIcon: load_icon(SM_CXICON, SM_CYICON),
        hIconSm: load_icon(SM_CXSMICON, SM_CYSMICON),
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    };
    assert_ne!(RegisterClassExW(&wc), 0);
    let hw = CreateWindowExW(
        0,
        class.as_ptr(),
        wide("Rusterino").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        740,
        800,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    assert!(!hw.is_null());
    for (kind, icon) in [(ICON_BIG, wc.hIcon), (ICON_SMALL, wc.hIconSm)] {
        SendMessageW(hw, WM_SETICON, kind as usize, icon as isize);
        if testing {
            assert!(!icon.is_null());
            assert_eq!(
                SendMessageW(hw, WM_GETICON, kind as usize, 0),
                icon as isize
            );
        }
    }
    chrome::custom_frame(hw);
    if testing {
        chrome::check_frame(hw);
    }
    let small = font(16, true);
    let edit = |hint: &str| {
        let e = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            0,
            0,
            0,
            0,
            hw,
            null_mut(),
            instance,
            null(),
        );
        assert!(!e.is_null());
        SendMessageW(e, WM_SETFONT, small as usize, 1);
        SendMessageW(e, 0x1501, 1, wide(hint).as_ptr() as isize);
        SendMessageW(e, 0xc5, 900, 0);
        e
    };
    let channel = edit("Channel or Twitch VOD link");
    let search = edit("");
    ShowWindow(search, SW_HIDE);
    ShowWindow(channel, SW_HIDE);
    let body_font = font(17, false);
    let title_font = font(19, true);
    let field_font = font(19, false);
    SendMessageW(search, WM_SETFONT, body_font as usize, 1);
    SendMessageW(search, 0xc5, 80, 0);
    windows_sys::Win32::UI::Shell::SetWindowSubclass(search, Some(composer_proc), 2, 0);
    windows_sys::Win32::UI::Shell::SetWindowSubclass(channel, Some(composer_proc), 3, 0);
    let input = edit("");
    SendMessageW(input, WM_SETFONT, field_font as usize, 1);
    SetWindowLongPtrW(input, GWLP_ID, 101);
    assert_ne!(
        windows_sys::Win32::UI::Shell::SetWindowSubclass(input, Some(composer_proc), 1, 0),
        0
    );
    let (account_tx, account_rx) = channel_pair();
    let find = edit("");
    ShowWindow(find, SW_HIDE);
    SendMessageW(find, WM_SETFONT, body_font as usize, 1);
    SendMessageW(find, 0xc5, 80, 0);
    SetWindowLongPtrW(find, GWLP_ID, 102);
    windows_sys::Win32::UI::Shell::SetWindowSubclass(find, Some(composer_proc), 4, 0);
    let reasons = CreateWindowExW(
        0,
        wide("EDIT").as_ptr(),
        null(),
        WS_CHILD | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
        0,
        0,
        0,
        0,
        hw,
        null_mut(),
        instance,
        null(),
    );
    assert!(!reasons.is_null());
    SendMessageW(reasons, WM_SETFONT, body_font as usize, 1);
    SendMessageW(reasons, 0xc5, 900, 0);
    let prefs = if testing {
        settings::Prefs::default()
    } else {
        settings::Prefs::load()
    };
    let mut a = Box::new(App {
        card: None,
        thread: None,
        checking: false,
        inline_waiting: false,
        inline_animating: false,
        checked_this_session: false,
        last_check: if testing {
            None
        } else {
            settings::LastCheck::load()
        },
        next_check: prefs.next_update_check(Instant::now(), true),
        prefs,
        panel: settings::Panel::new(find, reasons),
        pacing: if testing {
            Default::default()
        } else {
            pacing::Settings::load()
        },
        hover_since: None,
        next_preview: Instant::now(),
        selection: Selection::default(),
        history: History::default(),
        frozen_shift: 0,
        refreshing: [false; 3],
        next_refresh: Instant::now(),
        next_prune: Instant::now(),
        release: None,
        downloading: false,
        update_error: None,
        normal_launch: args.is_empty(),
        fast: false,
        hw,
        channel,
        input,
        rooms: vec![],
        closed: VecDeque::new(),
        active: 0,
        provider: 0,
        logins: Default::default(),
        cache: Cache::new(hw, testing),
        emoji: Default::default(),
        size: 16,
        normal: font(16, false),
        bold: font(16, true),
        small,
        account_tx,
        account_rx,
        pending: false,
        notice: String::new(),
        last: Instant::now(),
        picker: Default::default(),
        search,
        body_font,
        title_font,
        joining: false,
        link_to: None,
        tab_hover: tabs::Action::None,
        pointer: None,
        message_buttons: vec![],
        contexts: vec![],
        library: if testing {
            Default::default()
        } else {
            crate::library::Library::load()
        },
        suggestions: Default::default(),
        completion: Default::default(),
        testing,
        animating: false,
    });
    SetWindowLongPtrW(hw, GWLP_USERDATA, (&mut *a as *mut App) as isize);
    let mut bounds = RECT::default();
    GetClientRect(hw, &mut bounds);
    a.resize(bounds.right, bounds.bottom);
    a.zoom(a.size);
    if !testing {
        for (i, site) in SITES.into_iter().enumerate() {
            if auth::saved(site) {
                a.session(i, None)
            }
        }
        let saved = std::fs::read_to_string(auth::dir().join("tabs.txt")).unwrap_or_default();
        let list = if args.is_empty() {
            saved.lines().map(String::from).collect()
        } else {
            args
        };
        let mut restored: Vec<(usize, Site)> = Vec::new();
        for t in list {
            if t == "combine" {
                if let Some(r) = a.rooms.get_mut(a.active) {
                    r.restore_mix = true
                }
                continue;
            }
            if let Some(n) = t.strip_prefix("active=") {
                if let Ok(idx) = n.parse::<usize>()
                    && let Some(&(i, site)) = restored.get(idx)
                {
                    if a.rooms.get(i).is_none_or(|r| r.source(site).is_none()) {
                        continue;
                    }
                    if a.rooms[i].site == site {
                        a.select(i)
                    } else {
                        a.show_source(i, site)
                    }
                }
                continue;
            }
            if let Some(n) = t.strip_prefix("zoom=") {
                a.zoom(n.parse().unwrap_or(16));
                continue;
            }
            let linked = t.starts_with("link-") && !a.rooms.is_empty();
            let t = t.strip_prefix("link-").unwrap_or(&t);
            let (site, name) = t.split_once(':').unwrap_or(("twitch", &t));
            a.provider = match site {
                "kick" => 1,
                "youtube" => 2,
                _ => 0,
            };
            let site = SITES[a.provider];
            a.link_to = linked.then_some(a.active);
            set(channel, name);
            a.join();
            if !linked && !a.rooms.is_empty() {
                restored.push((a.active, site))
            }
            a.link_to = None;
        }
    }
    if !testing {
        if let Some(id) = draft_id {
            match a.recover_drafts(id) {
                Ok(()) => a.say("Drafts restored • review before sending"),
                Err(e) => a.say(e),
            }
        }
        ShowWindow(hw, SW_SHOW);
        UpdateWindow(hw);
        if a.rooms.is_empty() {
            a.start_join()
        } else {
            SetFocus(input);
        }
    }
    SetTimer(hw, 1, 80, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        a.take_paste();
        match msg.message {
            WM_PAINT if msg.hwnd == input => {
                DispatchMessageW(&msg);
                if GetWindowTextLengthW(input) > 0 {
                    a.paint_inline();
                } else {
                    a.inline_animating = false;
                    composer::fit(input, 0);
                }
                continue;
            }
            cache::IMAGE_READY if msg.hwnd == hw => {
                if a.cache.tick() {
                    if a.inline_waiting {
                        InvalidateRect(input, null(), 1);
                    }
                    a.update();
                }
                continue;
            }
            WM_TIMER if msg.hwnd == hw && msg.wParam == 1 => {
                if a.testing {
                    a.zoom(17);
                    assert_eq!(a.size, 17);
                    a.zoom(16);
                    assert_eq!(a.size, 16);
                    a.zoom(2);
                    assert_eq!(a.size, 10);
                    a.zoom(100);
                    assert_eq!(a.size, 36);
                    set(channel, "bad channel");
                    a.join();
                    assert!(a.rooms.is_empty() && !a.notice.is_empty());
                    let (tx, rx) = sync_channel(2);
                    let (cmd, out) = sync_channel(1);
                    let mut demo = Room::with_channels(Site::Twitch, "demo".into(), cmd, rx);
                    for text in ["one two", "three 😄 four"] {
                        tx.send(Event::Chat(Line {
                            name: "viewer".into(),
                            text: text.into(),
                            ..Default::default()
                        }))
                        .ok();
                    }
                    demo.tick(false);
                    a.rooms.push(demo);
                    a.select(0);
                    a.zoom(27);
                    // Updater probes run without showing a second window. Hidden
                    // windows do not receive a paint event from UpdateWindow.
                    let dc = GetDC(hw);
                    assert!(!dc.is_null());
                    a.paint(dc, bounds.right, bounds.bottom);
                    ReleaseDC(hw, dc);
                    chrome::check_tab_hits(hw, bounds.right);
                    profile::check(&mut a, bounds.right, bounds.bottom);
                    let at = |id, word| {
                        a.selection
                            .spans
                            .iter()
                            .find(|s| s.point == Point(id, word))
                            .copied()
                            .unwrap()
                    };
                    let first = at(1, 2);
                    let last = at(2, 2);
                    a.click(first.left + 1, first.top + 5);
                    a.finish_selection(last.left + 1, last.top + 5);
                    assert_eq!(a.selection.text, "two\r\nviewer: three 😄");
                    a.click(last.left + 1, last.top + 5);
                    a.finish_selection(last.left + 1, last.top + 5);
                    assert_eq!(a.selection.text, "three 😄 four");
                    set(input, "draft");
                    for (older, expected) in [
                        (true, "three 😄 four"),
                        (true, "two viewer: three 😄"),
                        (false, "three 😄 four"),
                        (false, "draft"),
                    ] {
                        assert!(a.recall(older));
                        assert_eq!(read(input), expected);
                    }
                    assert!(out.try_recv().is_err());
                    // Exercise the real EDIT control and a disconnected send queue.
                    let now = Instant::now();
                    let room = &mut a.rooms[0];
                    room.status = "Connected".into();
                    for id in 0..6 {
                        room.lines.push_back(Line {
                            live: Some((now, id.to_string())),
                            text: "Kappa".into(),
                            ..Default::default()
                        });
                    }
                    a.refresh_preview(now);
                    assert_eq!(read(input), "draft");
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_none()));
                    set(input, "");
                    a.refresh_preview(now);
                    assert!(!a.accept_preview()); // never accept before paint
                    PREVIEW.with_borrow_mut(|p| {
                        p.advance(Instant::now() + std::time::Duration::from_millis(80))
                    });
                    let dc = GetDC(input);
                    draw_preview(input, dc);
                    ReleaseDC(input, dc);
                    assert!(PREVIEW.with_borrow(|p| p.painted));
                    assert!(read(input).is_empty());
                    a.logins[0].token = "offline-test".into();
                    a.send(false);
                    assert!(out.try_recv().is_err());
                    assert!(a.accept_preview());
                    assert_eq!(read(input), "Kappa ");
                    assert!(out.try_recv().is_err());
                    a.send(false);
                    assert_eq!(out.try_recv().unwrap().text, "Kappa");
                    a.refresh_preview(now);
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_some()));
                    a.refresh_preview(now + std::time::Duration::from_secs(2));
                    a.refresh_preview(now + std::time::Duration::from_secs(3));
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_some()));
                    a.refresh_preview(now + std::time::Duration::from_secs(5));
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_none()));
                    assert!(!a.accept_preview());
                    set(input, "keep me");
                    a.send(true);
                    assert_eq!(out.try_recv().unwrap().text, "keep me");
                    assert_eq!(read(input), "keep me");
                    set(input, "");
                    assert!(a.recall(true));
                    assert_eq!(read(input), "keep me");
                    assert!(a.recall(false));
                    assert_eq!(read(input), "");
                    picker_test::check(&mut a);
                    assert!(out.try_recv().is_err());
                    set(input, "/me waves");
                    a.send(false);
                    assert_eq!(out.try_recv().unwrap().text, "/me waves");
                    a.select(0);
                    let (cmd, other_out) = sync_channel(2);
                    let (events, rx) = sync_channel(2);
                    let mut kick = Room::with_channels(Site::Kick, "demo".into(), cmd, rx);
                    events
                        .send(Event::Chat(Line::note("second platform")))
                        .unwrap();
                    kick.tick(false);
                    a.rooms[0].linked.push(kick);
                    set(input, "twitch draft");
                    a.show_source(0, Site::Kick);
                    assert_eq!(read(input), "");
                    set(input, "kick draft");
                    a.show_source(0, Site::Twitch);
                    assert_eq!(read(input), "twitch draft");
                    let drafts = a.draft_snapshot();
                    set(input, "");
                    a.rooms[0].linked[0].draft.clear();
                    a.apply_drafts(drafts).unwrap();
                    assert_eq!(read(input), "twitch draft");
                    assert_eq!(a.rooms[0].linked[0].draft, "kick draft");
                    a.rooms[0].combined = true;
                    a.select(0);
                    assert!(
                        a.workspace()
                            .windows(3)
                            .any(|w| w == ["twitch:demo", "link-kick:demo", "combine"])
                    );
                    let dc = GetDC(hw);
                    a.paint(dc, bounds.right, bounds.bottom);
                    ReleaseDC(hw, dc);
                    a.send(false);
                    assert_eq!(out.try_recv().unwrap().text, "twitch draft");
                    assert!(other_out.try_recv().is_err());
                    replies::check(&mut a, &events, &other_out, &out);
                    set(a.input, "");
                    scroll::check(&mut a, bounds.right, bounds.bottom);
                    completion::check_shortcuts(a.input);
                    pacing::check(&mut a, bounds.right, bounds.bottom);
                    settings::check(&mut a);
                    replies::check_context(&mut a);
                    groups::check_reopen(&mut a);
                    DestroyWindow(hw);
                } else {
                    a.tick()
                }
                continue;
            }
            WM_KEYDOWN if a.key(msg.wParam as u32) => continue,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_MBUTTONUP
                if msg.hwnd == hw
                    && chrome::over_preview(
                        msg.lParam as i16 as i32,
                        (msg.lParam >> 16) as i16 as i32,
                    ) =>
            {
                continue;
            }
            WM_LBUTTONDOWN if msg.hwnd == input && a.card.is_some() => {
                a.card = None;
                a.update();
            }
            WM_LBUTTONDOWN if msg.hwnd == input && a.picker.open => {
                a.close_picker();
            }
            WM_MOUSEMOVE if a.picker.open && msg.hwnd == hw => {
                a.picker_move(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
            }
            WM_LBUTTONUP if a.picker.dragging.take().is_some() => {
                ReleaseCapture();
                continue;
            }
            WM_MOUSEMOVE if msg.hwnd == hw && a.selection.anchor.is_some() => {
                a.selection
                    .drag(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                a.update();
                continue;
            }
            WM_LBUTTONUP if msg.hwnd == hw && a.selection.anchor.is_some() => {
                a.finish_selection(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                continue;
            }
            WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_MBUTTONUP
                if msg.hwnd == hw && (a.panel.open || a.card.is_some()) =>
            {
                continue;
            }
            WM_LBUTTONDBLCLK if msg.hwnd == hw => {
                let (x, y) = (msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                let mut client = RECT::default();
                GetClientRect(hw, &mut client);
                if y < chrome::HEIGHT {
                    continue;
                }
                if !a.picker.open && (a.chat_top()..client.bottom - composer_height()).contains(&y)
                {
                    a.copy_chat()
                } else {
                    a.click(x, y)
                }
                continue;
            }
            WM_RBUTTONUP | WM_MBUTTONUP if msg.hwnd == hw => {
                a.secondary(
                    msg.lParam as i16 as i32,
                    (msg.lParam >> 16) as i16 as i32,
                    msg.message == WM_MBUTTONUP,
                );
                continue;
            }
            WM_LBUTTONDOWN if msg.hwnd == hw => {
                a.click(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                continue;
            }
            WM_MOUSEWHEEL => {
                let d = ((msg.wParam >> 16) as i16 as i32).signum();
                if chrome::scroll_preview(d) {
                    a.update()
                } else if let Some(card) = &mut a.card {
                    card.scroll_by(d * 72);
                    a.update()
                } else if a.panel.open {
                    a.panel_scroll(-d * 94)
                } else if a.picker.open {
                    a.picker_scroll(-d * 120)
                } else if GetKeyState(17) < 0 {
                    a.zoom(a.size + d)
                } else if !a.suggestion_wheel(d) {
                    a.scroll(a.prefs.wheel * d)
                }
                continue;
            }
            _ => {}
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if !testing && a.normal_launch {
        let _ = a.save_workspace();
    }
    for replay in a.rooms.iter_mut().filter_map(|room| room.replay.as_mut()) {
        replay.shutdown();
    }
}
#[test]
fn glide_retargets_without_jumping() {
    use std::time::Duration;
    let mut g = Glide::default();
    let t = Instant::now();
    g.push(60, 120, t);
    assert_eq!(g.position(t), 60);
    let midway = t + Duration::from_millis(90);
    let y = g.position(midway);
    assert!((12..20).contains(&y));
    g.push(31, 120, midway);
    assert_eq!(g.position(midway), y + 31);
    g.push(1000, 120, midway);
    assert_eq!(g.position(midway), 120);
    assert_eq!(g.position(midway + Duration::from_millis(190)), 0);
}
fn channel_pair() -> (Sender<Account>, Receiver<Account>) {
    channel()
}
