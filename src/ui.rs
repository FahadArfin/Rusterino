#![allow(unsafe_op_in_unsafe_fn)]
use crate::{
    auth,
    chat::*,
    emotes::{self, Bitmap},
    selection::{self, History, Point, Range, Selection, Span},
};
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
const BG: u32 = 0x15161b;
const PANEL: u32 = 0x202128;
const FIELD: u32 = 0x30313c;
const MUTED: u32 = 0xa7aabb;
const WHITE: u32 = 0xf1f1f6;
const ACCENT: u32 = 0xb49aff;
const COLORS: [u32; 3] = [ACCENT, 0x69e577, 0xff797d];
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
        wide("Segoe UI").as_ptr(),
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
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: b.w,
        biHeight: -b.h,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() {
        return;
    }
    let pixels = b.pixels();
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
        b.w,
        b.h,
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
#[derive(Default)]
struct Preview {
    offered: Option<String>,
    painted: bool,
}
thread_local! {
    static PREVIEW: std::cell::RefCell<Preview>=std::cell::RefCell::new(Preview::default());
}
unsafe fn offer(input: HWND, text: Option<&str>) {
    let changed = PREVIEW.with_borrow_mut(|p| {
        if p.offered.as_deref() == text {
            return false;
        }
        p.offered = text.map(str::to_owned);
        p.painted = false;
        true
    });
    if changed {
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
        let Some(text) = &p.offered else { return };
        let chars = wide(text);
        let mut sz = SIZE::default();
        if GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32 - 1, &mut sz) == 0
            || sz.cx + 54 > bounds.right
        {
            return;
        }
        label(dc, 4, 0, sz.cx + 3, bounds.bottom, text, 0xa0a1ae, false);
        rect(dc, sz.cx + 14, 1, 36, bounds.bottom - 2, 0x424350);
        label(dc, sz.cx + 14, 0, 36, bounds.bottom, "Tab", 0xccced8, true);
        p.painted = true;
    });
    RestoreDC(dc, saved);
}
unsafe extern "system" fn composer_proc(
    input: HWND,
    m: u32,
    w: usize,
    l: isize,
    _id: usize,
    _data: usize,
) -> isize {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    let result = DefSubclassProc(input, m, w, l);
    if m == WM_PAINT && PREVIEW.with_borrow(|p| p.offered.is_some()) {
        let dc = GetDC(input);
        draw_preview(input, dc);
        ReleaseDC(input, dc);
    }
    result
}
struct Room {
    dismissed: Option<String>,
    sequence: u64,
    glide: Glide,
    striped: bool,
    site: Site,
    name: String,
    lines: VecDeque<Line>,
    offset: usize,
    unread: usize,
    status: String,
    icons: HashMap<String, String>,
    cmd: SyncSender<String>,
    events: Receiver<Event>,
    draft: String,
}
impl Room {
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
        cmd: SyncSender<String>,
        events: Receiver<Event>,
    ) -> Self {
        Self {
            glide: Glide::default(),
            sequence: 0,
            dismissed: None,
            striped: false,
            site,
            name,
            lines: Default::default(),
            offset: 0,
            unread: 0,
            status: "Connecting…".into(),
            icons: Default::default(),
            cmd,
            events,
            draft: String::new(),
        }
    }
    fn trend(&self, now: Instant) -> Option<&str> {
        if self.offset > 0
            || !(self.status.starts_with("Connected") || self.status.starts_with("Recent"))
        {
            return None;
        }
        crate::trend::winner(&self.lines, &self.icons, self.site, now)
    }
    fn tick(&mut self, active: bool) -> bool {
        let mut dirty = false;
        for e in self.events.try_iter().take(150) {
            dirty = true;
            match e {
                Event::Chat(mut l) => {
                    self.sequence += 1;
                    l.seq = self.sequence;
                    if active && self.offset == 0 {
                        self.glide.pending += 1
                    }
                    self.lines.push_back(l);
                    if self.lines.len() > 350 {
                        self.striped = !self.striped;
                        self.lines.pop_front();
                    }
                    if self.offset > 0 {
                        self.offset += 1
                    }
                    if !active {
                        self.unread += 1
                    }
                }
                Event::Status(t) => self.status = t,
                Event::Emotes(m) => self.icons.extend(m),
                Event::Remove(id) => self.lines.retain(|l| l.id != id),
                Event::Clear(name) => self
                    .lines
                    .retain(|l| !name.is_empty() && !l.name.eq_ignore_ascii_case(&name)),
            }
        }
        self.offset = self.offset.min(self.lines.len().saturating_sub(1));
        dirty
    }
}
type Images = HashMap<String, Option<Bitmap>>;
struct Cache {
    map: Images,
    order: VecDeque<String>,
    queue: SyncSender<String>,
    rx: Receiver<(String, Option<Bitmap>)>,
}
impl Cache {
    fn new() -> Self {
        let (queue, jobs) = sync_channel::<String>(64);
        let (tx, rx) = sync_channel(32);
        thread::spawn(move || {
            for url in jobs {
                let img = emotes::fetch(&url);
                if tx.send((url, img)).is_err() {
                    break;
                }
            }
        });
        Self {
            map: Default::default(),
            order: Default::default(),
            queue,
            rx,
        }
    }
    fn get(&mut self, url: &str) -> Option<&Bitmap> {
        if !self.map.contains_key(url) && self.queue.try_send(url.into()).is_ok() {
            if self.order.len() >= 192
                && let Some(key) = self.order.pop_front()
            {
                self.map.remove(&key);
            }
            self.order.push_back(url.into());
            self.map.insert(url.into(), None);
        }
        self.map.get(url)?.as_ref()
    }
    fn tick(&mut self) -> bool {
        let mut dirty = false;
        for (url, b) in self.rx.try_iter() {
            if let Some(slot) = self.map.get_mut(&url) {
                *slot = b;
                dirty = true
            }
        }
        dirty
    }
}
enum Account {
    Session(usize, Result<Login>),
    Checked(Result<Option<crate::update::Release>>, bool),
    Downloaded(Result<Vec<u8>>),
    Notice(String),
    Done(usize, Result<Login>),
}
struct App {
    next_preview: Instant,
    selection: Selection,
    history: History,
    frozen_shift: i32,
    refreshing: [bool; 3],
    next_refresh: Instant,
    next_check: Instant,
    release: Option<crate::update::Release>,
    downloading: bool,
    normal_launch: bool,
    fast: bool,
    hw: HWND,
    channel: HWND,
    input: HWND,
    rooms: Vec<Room>,
    active: usize,
    provider: usize,
    logins: [Login; 3],
    cache: Cache,
    size: i32,
    normal: HFONT,
    bold: HFONT,
    small: HFONT,
    account_tx: Sender<Account>,
    account_rx: Receiver<Account>,
    pending: bool,
    notice: String,
    last: Instant,
    first_tab: usize,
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
        MoveWindow(self.channel, 126, 16, (w - 334).max(30), 23, 1);
        MoveWindow(self.input, 22, h - 45, (w - 138).max(50), 24, 1);
    }
    unsafe fn zoom(&mut self, n: i32) {
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.glide = Glide::default()
        }
        self.size = n.clamp(10, 36);
        DeleteObject(self.normal);
        DeleteObject(self.bold);
        self.normal = font(self.size, false);
        self.bold = font(self.size, true);
        self.update()
    }
    unsafe fn select(&mut self, i: usize) {
        offer(self.input, None);
        self.next_preview = Instant::now();
        self.selection = Selection::default();
        self.history.reset();
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.draft = read(self.input)
        }
        self.active = i;
        self.notice.clear();
        if let Some(r) = self.rooms.get_mut(i) {
            r.glide = Glide::default();
            self.provider = r.site as usize;
            r.unread = 0;
            set(self.input, &r.draft);
            set(self.channel, &r.name);
            SetFocus(self.input);
        } else {
            set(self.input, "");
            SetFocus(self.channel);
        }
        self.update()
    }
    unsafe fn join(&mut self) {
        let site = SITES[self.provider];
        let Some(name) = site.parse(&read(self.channel)) else {
            self.say(if site == Site::YouTube {
                "Paste a YouTube live URL or video ID"
            } else {
                "Enter a channel name or URL"
            });
            return;
        };
        if let Some(i) = self
            .rooms
            .iter()
            .position(|r| r.site == site && r.name == name)
        {
            self.select(i);
            return;
        }
        if self.rooms.len() >= 8 {
            self.say("Close a tab first • 8 channels maximum");
            return;
        }
        self.rooms
            .push(Room::new(site, name, self.logins[self.provider].clone()));
        self.select(self.rooms.len() - 1)
    }
    unsafe fn close(&mut self, i: usize) {
        if i >= self.rooms.len() {
            return;
        }
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.draft = read(self.input)
        }
        self.rooms.remove(i);
        let next =
            (self.active - usize::from(i < self.active)).min(self.rooms.len().saturating_sub(1));
        self.active = usize::MAX;
        self.select(next)
    }
    unsafe fn send(&mut self) {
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
        if t.len() > 450 || t.contains(['\r', '\n']) {
            self.say("Message too long • 450 bytes maximum");
            return;
        }
        if r.cmd.try_send(t.into()).is_ok() {
            self.history.reset();
            set(self.input, "")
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
        let mut items = Vec::new();
        for (i, site) in SITES.iter().enumerate() {
            items.push(if self.logins[i].token.is_empty() {
                format!("Sign in to {site:?}")
            } else {
                format!("Sign out • {}", self.logins[i].name)
            })
        }
        items.push("API settings…".into());
        items.push("Reconnect current channel".into());
        items.push(format!(
            "Check for updates   •   v0.2.{}",
            crate::update::build()
        ));
        let n = self.menu(&items, self.width() - 195, 48);
        if n == 6 {
            self.check(true);
            return;
        }
        if n == 4 {
            auth::settings();
            self.say("Save providers.json, then sign in or reconnect");
            return;
        }
        if n == 5 {
            if let Some(r) = self.rooms.get_mut(self.active) {
                *r = Room::new(r.site, r.name.clone(), self.logins[r.site as usize].clone());
            }
            self.notice.clear();
            self.update();
            return;
        }
        if n == 0 {
            return;
        }
        let i = n - 1;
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
        if self.pending {
            self.say("Sign-in already in progress");
            return;
        }
        self.pending = true;
        self.say("Starting sign-in…");
        let tx = self.account_tx.clone();
        thread::spawn(move || {
            let res = auth::login(SITES[i], |s| {
                let _ = tx.send(Account::Notice(s));
            });
            let _ = tx.send(Account::Done(i, res));
        });
    }
    fn reconnect(&mut self, i: usize, login: Login) {
        self.logins[i] = login;
        for r in &mut self.rooms {
            if r.site == SITES[i] {
                let mut next = Room::new(r.site, r.name.clone(), self.logins[i].clone());
                next.draft = std::mem::take(&mut r.draft);
                if r.site == Site::Twitch {
                    next.lines = std::mem::take(&mut r.lines);
                    next.sequence = r.sequence;
                    next.offset = r.offset;
                    next.striped = r.striped;
                }
                *r = next;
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
        self.next_check = Instant::now() + std::time::Duration::from_secs(14400);
        let tx = self.account_tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Account::Checked(crate::update::check(), manual));
        });
    }
    fn workspace(&self) -> Vec<String> {
        let mut list = vec![format!("zoom={}", self.size)];
        for r in &self.rooms {
            list.push(format!(
                "{}:{}",
                format!("{:?}", r.site).to_lowercase(),
                r.name
            ))
        }
        list.push(format!("active={}", self.active));
        list
    }
    fn save_workspace(&self) -> Result<()> {
        std::fs::write(auth::dir().join("tabs.txt"), self.workspace().join("\n"))
            .map_err(|_| "Could not save tabs")
    }
    unsafe fn begin_update(&mut self) {
        if self.downloading {
            return;
        }
        if self.pending || self.refreshing.contains(&true) {
            self.say("Finish sign-in before updating");
            return;
        }
        if !read(self.input).is_empty()
            || self
                .rooms
                .iter()
                .enumerate()
                .any(|(i, r)| i != self.active && !r.draft.is_empty())
        {
            self.say("Send or clear your drafts before updating");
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
            offer(self.input, None);
            return;
        };
        let winner = room.trend(now);
        let display = winner.is_some()
            && winner != room.dismissed.as_deref()
            && GetWindowTextLengthW(self.input) == 0;
        offer(self.input, if display { winner } else { None });
        if winner != room.dismissed.as_deref() {
            room.dismissed = None
        }
    }
    unsafe fn accept_preview(&mut self) -> bool {
        if GetWindowTextLengthW(self.input) != 0 {
            return false;
        }
        let Some(text) = PREVIEW.with_borrow(|p| p.offered.clone().filter(|_| p.painted)) else {
            return false;
        };
        let active = self
            .rooms
            .get(self.active)
            .and_then(|r| r.trend(Instant::now()));
        offer(self.input, None);
        if active == Some(text.as_str()) {
            self.history.reset();
            SendMessageW(self.input, 0xc2, 1, wide(&text).as_ptr() as isize);
        }
        true
    }
    unsafe fn tick(&mut self) {
        if self.selection.anchor.is_some() {
            offer(self.input, None);
        }
        if self.selection.anchor.is_some() {
            if GetCapture() == self.hw {
                return;
            }
            self.selection.anchor = None;
            self.update();
        }
        if Instant::now() >= self.next_check {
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
        let mut dirty = self.cache.tick() || self.animating;
        while let Ok(a) = self.account_rx.try_recv() {
            match a {
                Account::Checked(result, manual) => match result {
                    Ok(Some(r)) => {
                        self.release = Some(r);
                        dirty = true;
                        if manual {
                            self.say("Update available")
                        }
                    }
                    Ok(None) if manual => self.say("You have the latest build"),
                    Err(_) if manual => self.say("Update check unavailable"),
                    _ => {}
                },
                Account::Downloaded(result) => {
                    self.downloading = false;
                    let result = result.and_then(|bytes| {
                        if self.pending
                            || !read(self.input).is_empty()
                            || self
                                .rooms
                                .iter()
                                .enumerate()
                                .any(|(i, r)| i != self.active && !r.draft.is_empty())
                        {
                            return Err("Finish sign-in or clear drafts and retry");
                        }
                        let args = if self.normal_launch {
                            self.save_workspace()?;
                            vec![]
                        } else {
                            self.workspace()
                        };
                        crate::update::install(&bytes, &args)
                    });
                    if let Err(e) = result {
                        self.say(e)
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
        if !self.pending && !self.notice.is_empty() && self.last.elapsed().as_secs() > 8 {
            self.notice.clear();
            dirty = true
        }
        for (i, r) in self.rooms.iter_mut().enumerate() {
            dirty |= r.tick(self.active == i)
        }
        let now = Instant::now();
        if now >= self.next_preview {
            self.refresh_preview(now)
        }
        let moving = self
            .rooms
            .get(self.active)
            .is_some_and(|r| r.glide.pending > 0 || r.glide.position(Instant::now()) > 0);
        dirty |= self.fast || moving;
        if self.fast != moving {
            self.fast = moving;
            SetTimer(self.hw, 1, if moving { 15 } else { 65 }, None);
        }
        if dirty {
            self.update()
        }
    }
    unsafe fn width(&self) -> i32 {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        r.right
    }

    unsafe fn paint(&mut self, screen: HDC, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let prev = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT as i32);
        SelectObject(dc, self.small);
        rect(dc, 0, 0, w, h, BG);
        rect(dc, 0, 0, w, 54, PANEL);
        rect(dc, 12, 10, 98, 34, FIELD);
        label(
            dc,
            12,
            10,
            98,
            34,
            &format!("{:?}  ▾", SITES[self.provider]),
            COLORS[self.provider],
            true,
        );
        rect(dc, 118, 10, w - 318, 34, FIELD);
        rect(dc, w - 192, 10, 68, 34, ACCENT);
        label(dc, w - 192, 10, 68, 34, "Join", BG, true);
        label(dc, w - 119, 10, 111, 34, "Accounts  ▾", WHITE, true);
        let visible = ((w - 12) / 154).max(1) as usize;
        self.first_tab = self
            .first_tab
            .min(self.active)
            .min(self.rooms.len().saturating_sub(visible))
            .max((self.active + 1).saturating_sub(visible));
        for (n, r) in self
            .rooms
            .iter()
            .enumerate()
            .skip(self.first_tab)
            .take(visible)
        {
            let x = 8 + 154 * (n - self.first_tab) as i32;
            let c = COLORS[r.site as usize];
            if n == self.active {
                rect(dc, x, 58, 151, 35, PANEL);
                rect(dc, x, 91, 151, 2, c)
            }
            let mut title = format!("#{}", r.name);
            if r.unread > 0 {
                title = format!("{}  {title}", r.unread.min(999))
            }
            label(dc, x + 10, 58, 110, 33, &title, c, false);
            label(dc, x + 121, 58, 29, 33, "×", MUTED, true);
        }
        if self.rooms.len() > visible {
            label(dc, w - 38, 59, 35, 32, "☰", WHITE, true)
        }
        self.animating = false;
        self.selection.spans.clear();
        let mut status = "Choose a service and join a channel".to_owned();
        let mut action = "Join";
        if let Some(r) = self.rooms.get_mut(self.active) {
            let login = &self.logins[r.site as usize];
            action = if login.token.is_empty() {
                "Sign in"
            } else {
                "Send"
            };
            let who = if login.name.is_empty() {
                "Guest"
            } else {
                &login.name
            };
            status = format!("{:?}   •   {}   •   {who}", r.site, r.status);
            if !r.icons.is_empty() {
                status.push_str(&format!("   •   {} emotes", r.icons.len()))
            }
            if r.offset > 0 {
                status = "Paused   •   Click here or press End to resume".into()
            }
            if GetFocus() == self.hw && self.selection.range.is_some() {
                status = "Ctrl+C  Copy    •    ↑ ↓  Recall    •    Esc  Clear".into()
            }
            if r.lines.is_empty() {
                label(dc, 16, h / 2 - 34, w - 32, 32, &r.status, WHITE, true);
                label(
                    dc,
                    16,
                    h / 2,
                    w - 32,
                    32,
                    "Waiting for chat messages",
                    MUTED,
                    true,
                )
            }
            let saved = SaveDC(dc);
            IntersectClipRect(dc, 0, 94, w, h - 92);
            let mut bottom = h - 96;
            let mut rows = Vec::new();
            let mut added = 0;
            let cap = (self.size + 15) * 4;
            for (i, l) in r.lines.iter().enumerate().rev().skip(r.offset) {
                let lineh = self.size + 9;
                let mut spans = Vec::new();
                let mut x = 14;
                let mut row = 0;
                let mut name = l.name.clone();
                if !name.is_empty() {
                    name.push(':')
                }
                let mut add = |word: &str, bold: bool| {
                    let url = if bold {
                        None
                    } else {
                        l.icons.get(word).or_else(|| r.icons.get(word))
                    };
                    let img = url.and_then(|u| self.cache.get(u));
                    let mut extent = SIZE::default();
                    let chars = wide(word);
                    SelectObject(dc, if bold { self.bold } else { self.normal });
                    GetTextExtentPoint32W(dc, chars.as_ptr(), chars.len() as i32 - 1, &mut extent);
                    let width = img
                        .map(|b| (lineh - 1) * b.w / b.h.max(1))
                        .unwrap_or(extent.cx)
                        .min(w - 28);
                    if x + width > w - 12 && x > 14 {
                        x = 14;
                        row += 1
                    }
                    spans.push((
                        x,
                        row,
                        width,
                        word.to_string(),
                        bold,
                        if img.is_some() { url.cloned() } else { None },
                    ));
                    x += width + self.size / 3;
                };
                if !name.is_empty() {
                    add(&name, true)
                }
                for word in l.text.split_whitespace().take(500) {
                    add(word, false)
                }
                let height = (row + 1) * lineh + 6;
                if rows.len() < r.glide.pending {
                    added += height
                }
                bottom -= height;
                rows.push((i, l, bottom, height, spans));
                if bottom + cap < 94 {
                    break;
                }
            }
            let now = Instant::now();
            if r.glide.pending > 0 {
                r.glide.push(added, cap, now)
            }
            if self.selection.anchor.is_none() {
                self.frozen_shift = r.glide.position(now)
            }
            let shift = self.frozen_shift;
            let lineh = self.size + 9;
            for (i, l, base, height, spans) in rows {
                let bottom = base + shift;
                if bottom >= h - 92 {
                    continue;
                }
                if (i % 2 == 0) != r.striped {
                    rect(dc, 0, bottom, w, height, 0x1a1b21)
                }
                for (index, (x, row, width, word, bold, url)) in spans.into_iter().enumerate() {
                    let y = bottom + 3 + row * lineh;
                    if y + lineh < 94 || y >= h - 92 {
                        continue;
                    }
                    let point = Point(l.seq, index + usize::from(l.name.is_empty()));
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
                    if self
                        .selection
                        .range
                        .is_some_and(|range| range.contains(point))
                    {
                        rect(dc, x - 2, y, width + 4, lineh, 0x514389);
                    }
                    if let Some(url) = url
                        && let Some(Some(b)) = self.cache.map.get(&url)
                    {
                        self.animating |= b.animated() && y + lineh >= 94;
                        icon(dc, b, x, y, width, lineh - 1);
                        continue;
                    }
                    SelectObject(dc, if bold { self.bold } else { self.normal });
                    let c = if bold {
                        if l.color == 0 {
                            [0x79d7ff, 0xf3ad86, 0xd7a6ff, 0x70deb9, 0xfe94b9]
                                [l.name.bytes().map(usize::from).sum::<usize>() % 5]
                        } else {
                            l.color | 0x505050
                        }
                    } else if l.name.is_empty() {
                        MUTED
                    } else {
                        WHITE
                    };
                    label(dc, x, y, width + 2, lineh, &word, c, false);
                }
                if bottom < 94 {
                    break;
                }
            }
            RestoreDC(dc, saved);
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
                "Enter a Twitch or Kick channel, or a YouTube live URL.",
                WHITE,
                true,
            );
            label(
                dc,
                10,
                h / 2 + 18,
                w - 20,
                28,
                "Ctrl + T   New channel      Ctrl + wheel   Zoom      Ctrl + W   Close",
                MUTED,
                true,
            );
        }
        rect(dc, 0, h - 92, w, 92, PANEL);
        SelectObject(dc, self.small);
        label(
            dc,
            14,
            h - 92,
            w - if self.release.is_some() { 283 } else { 158 },
            32,
            if self.notice.is_empty() {
                &status
            } else {
                &self.notice
            },
            if self.notice.is_empty() {
                MUTED
            } else {
                0xffc77b
            },
            false,
        );
        if let Some(r) = &self.release {
            rect(dc, w - 263, h - 89, 122, 26, ACCENT);
            label(
                dc,
                w - 263,
                h - 89,
                122,
                26,
                &if self.downloading {
                    "Updating…".into()
                } else {
                    format!("Update 0.2.{}", r.number)
                },
                BG,
                true,
            )
        }
        for (x, n, t) in [
            (w - 135, 36, "−".to_string()),
            (w - 99, 58, format!("{}%", self.size * 100 / 16)),
            (w - 41, 36, "+".to_string()),
        ] {
            label(dc, x, h - 92, n, 32, &t, WHITE, true)
        }
        rect(dc, 12, h - 54, w - 116, 41, FIELD);
        rect(dc, w - 96, h - 54, 84, 41, ACCENT);
        label(dc, w - 96, h - 54, 84, 41, action, BG, true);
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, prev);
        DeleteObject(bmp);
        DeleteDC(dc);
    }
    unsafe fn click(&mut self, x: i32, y: i32) {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        let (w, h) = (r.right, r.bottom);
        if (94..h - 92).contains(&y) {
            self.notice.clear();
            self.selection.text.clear();
            self.selection.range = None;
            if let Some(point) = self.selection.hit(x, y) {
                SetFocus(self.hw);
                self.selection.anchor = Some((point, x, y));
                self.selection.range = Some(Range::message(point.0));
                if !self.testing {
                    SetCapture(self.hw);
                }
            }
            self.update();
        } else if y < 54 {
            if x < 115 {
                let n = self.menu(&["Twitch".into(), "Kick".into(), "YouTube".into()], 12, 47);
                if n > 0 {
                    self.provider = n - 1;
                    set(self.channel, "");
                    SetFocus(self.channel);
                    self.update()
                }
            } else if x > w - 122 {
                self.accounts()
            } else if x > w - 200 {
                self.join()
            }
        } else if y < 94 {
            if x >= w - 38 && self.rooms.len() > ((w - 12) / 154) as usize {
                let n = self.menu(
                    &self
                        .rooms
                        .iter()
                        .map(|r| format!("{:?} • {}", r.site, r.name))
                        .collect::<Vec<_>>(),
                    w - 180,
                    90,
                );
                if n > 0 {
                    self.select(n - 1)
                }
            } else if x >= 8 {
                let i = self.first_tab + ((x - 8) / 154) as usize;
                if i < self.rooms.len() {
                    if (x - 8) % 154 >= 121 {
                        self.close(i)
                    } else {
                        self.select(i)
                    }
                }
            }
        } else if y >= h - 58 && x > w - 102 {
            self.send()
        } else if y >= h - 92 && y < h - 58 {
            if x >= w - 135 {
                self.zoom(if x < w - 99 {
                    self.size - 1
                } else if x < w - 41 {
                    16
                } else {
                    self.size + 1
                })
            } else if self.release.is_some() && (w - 263..w - 141).contains(&x) {
                self.begin_update()
            } else if let Some(r) = self.rooms.get_mut(self.active) {
                r.offset = 0;
                self.update()
            }
        }
    }
    unsafe fn scroll(&mut self, d: i32) {
        offer(self.input, None);
        if self.selection.anchor.is_some() {
            return;
        }
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.glide = Glide::default();
            r.offset =
                (r.offset as i32 + d).clamp(0, r.lines.len().saturating_sub(1) as i32) as usize;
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
            self.selection.text = range.text(&room.lines);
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
        if !(94..bounds.bottom - 92).contains(&y) {
            return;
        }
        let Some(p) = self.selection.hit(x, y) else {
            return;
        };
        let Some(r) = self.rooms.get(self.active) else {
            return;
        };
        let body = Range::message(p.0).text(&r.lines);
        let full = Range(Point(p.0, 0), Point(p.0, usize::MAX)).text(&r.lines);
        let mut items = vec![
            "Copy message".into(),
            "Copy with username".into(),
            "Insert into draft".into(),
        ];
        if self.selection.range.is_some_and(|a| a.contains(p)) && !self.selection.text.is_empty() {
            items.push("Copy selection".into())
        }
        match self.menu(&items, x, y) {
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
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        let focus = GetFocus();
        match (ctrl, k) {
            (false, 27) if focus == self.input && PREVIEW.with_borrow(|p| p.painted) => {
                if let Some(room) = self.rooms.get_mut(self.active) {
                    room.dismissed = PREVIEW.with_borrow(|p| p.offered.clone())
                }
                offer(self.input, None);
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
            (false, 38 | 40)
                if (focus == self.input || focus == self.hw)
                    && GetKeyState(VK_SHIFT as i32) >= 0 =>
            {
                return self.recall(k == 38);
            }
            (_, 13) if focus == self.hw => {
                SetFocus(self.input);
            }
            (_, 13) => {
                if GetFocus() == self.channel {
                    self.join()
                } else {
                    self.send()
                }
            }
            (true, 187 | 107) => self.zoom(self.size + 1),
            (true, 189 | 109) => self.zoom(self.size - 1),
            (true, 48 | 96) => self.zoom(16),
            (true, 84 | 76) => {
                SetFocus(self.channel);
                SendMessageW(self.channel, 0xb1, 0, -1);
            }
            (true, 87) => self.close(self.active),
            (true, 9) if !self.rooms.is_empty() => {
                self.select((self.active + 1) % self.rooms.len())
            }
            (false, 9) => {
                if focus == self.input && GetKeyState(VK_SHIFT as i32) >= 0 && self.accept_preview()
                {
                    return true;
                }
                SetFocus(if GetFocus() == self.channel {
                    self.input
                } else {
                    self.channel
                });
            }
            (_, 33) => self.scroll(10),
            (_, 34) => self.scroll(-10),
            (_, 35) if self.rooms.get(self.active).is_some_and(|r| r.offset > 0) => {
                self.scroll(-400)
            }
            _ => return false,
        }
        true
    }
}

unsafe extern "system" fn proc(hw: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_ERASEBKGND => return 1,
        WM_COMMAND if w >> 16 == 0x300 && l != 0 => {
            // A native edit may repaint only the characters that changed.
            // Clear the entire ghost, including its Tab hint, on the first edit.
            if GetDlgCtrlID(l as HWND) == 101 {
                offer(l as HWND, None)
            }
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
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let testing = args.iter().any(|a| a == "--self-test");
    let instance = GetModuleHandleW(null());
    let class = wide("RusterinoDesktop");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    };
    assert_ne!(RegisterClassW(&wc), 0);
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
    let channel = edit("Channel or live URL");
    let input = edit("");
    SetWindowLongPtrW(input, GWLP_ID, 101);
    assert_ne!(
        windows_sys::Win32::UI::Shell::SetWindowSubclass(input, Some(composer_proc), 1, 0),
        0
    );
    let (account_tx, account_rx) = channel_pair();
    let mut a = Box::new(App {
        next_preview: Instant::now(),
        selection: Selection::default(),
        history: History::default(),
        frozen_shift: 0,
        refreshing: [false; 3],
        next_refresh: Instant::now(),
        next_check: Instant::now(),
        release: None,
        downloading: false,
        normal_launch: args.is_empty(),
        fast: false,
        hw,
        channel,
        input,
        rooms: vec![],
        active: 0,
        provider: 0,
        logins: Default::default(),
        cache: Cache::new(),
        size: 16,
        normal: font(16, false),
        bold: font(16, true),
        small,
        account_tx,
        account_rx,
        pending: false,
        notice: String::new(),
        last: Instant::now(),
        first_tab: 0,
        testing,
        animating: false,
    });
    SetWindowLongPtrW(hw, GWLP_USERDATA, (&mut *a as *mut App) as isize);
    let mut bounds = RECT::default();
    GetClientRect(hw, &mut bounds);
    a.resize(bounds.right, bounds.bottom);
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
        for t in list {
            if let Some(n) = t.strip_prefix("active=") {
                if let Ok(idx) = n.parse::<usize>()
                    && idx < a.rooms.len()
                {
                    a.select(idx)
                }
                continue;
            }
            if let Some(n) = t.strip_prefix("zoom=") {
                a.zoom(n.parse().unwrap_or(16));
                continue;
            }
            let (site, name) = t.split_once(':').unwrap_or(("twitch", &t));
            a.provider = match site {
                "kick" => 1,
                "youtube" => 2,
                _ => 0,
            };
            set(channel, name);
            a.join();
        }
    }
    if !testing {
        ShowWindow(hw, SW_SHOW);
        UpdateWindow(hw);
        SetFocus(channel);
        SendMessageW(channel, 0xb1, 0, -1);
    }
    SetTimer(hw, 1, 80, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        match msg.message {
            WM_TIMER if msg.hwnd == hw => {
                if a.testing {
                    let height = bounds.bottom;
                    a.click(bounds.right - 20, height - 75);
                    assert_eq!(a.size, 17);
                    a.click(bounds.right - 80, height - 75);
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
                    let dc = GetDC(input);
                    draw_preview(input, dc);
                    ReleaseDC(input, dc);
                    assert!(PREVIEW.with_borrow(|p| p.painted));
                    assert!(read(input).is_empty());
                    a.logins[0].token = "offline-test".into();
                    a.send();
                    assert!(out.try_recv().is_err());
                    assert!(a.accept_preview());
                    assert_eq!(read(input), "Kappa");
                    assert!(out.try_recv().is_err());
                    a.send();
                    assert_eq!(out.try_recv().unwrap(), "Kappa");
                    a.refresh_preview(now);
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_some()));
                    a.refresh_preview(now + std::time::Duration::from_secs(3));
                    assert!(PREVIEW.with_borrow(|p| p.offered.is_none()));
                    assert!(!a.accept_preview());
                    DestroyWindow(hw);
                } else {
                    a.tick()
                }
                continue;
            }
            WM_KEYDOWN if a.key(msg.wParam as u32) => continue,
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
            WM_LBUTTONDBLCLK if msg.hwnd == hw => {
                let (x, y) = (msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                let mut client = RECT::default();
                GetClientRect(hw, &mut client);
                if (94..client.bottom - 92).contains(&y) {
                    a.copy_chat()
                } else {
                    a.click(x, y)
                }
                continue;
            }
            WM_RBUTTONUP if msg.hwnd == hw => {
                a.context(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                continue;
            }
            WM_LBUTTONDOWN if msg.hwnd == hw => {
                a.click(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                continue;
            }
            WM_MOUSEWHEEL => {
                let d = ((msg.wParam >> 16) as i16 as i32).signum();
                if GetKeyState(17) < 0 {
                    a.zoom(a.size + d)
                } else {
                    a.scroll(3 * d)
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
