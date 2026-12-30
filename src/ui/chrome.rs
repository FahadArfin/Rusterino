//! Native caption with client-drawn controls. The draggable area uses normal
//! nonclient hit testing so Windows retains moving, sizing and snapping.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;

pub(super) const HEIGHT: i32 = 40;
const BUTTON: i32 = 32;
const INK: u32 = 0xf6f5f5;
const ORANGE: u32 = 0xff813b;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Settings,
    Update,
    Minimize,
    Maximize,
    Close,
}

// Rusterino has one top-level window on its UI thread. Keep hit-test state
// separate from App so synchronous native messages never alias a paint borrow.
thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static PROGRESS: Cell<f32> = const { Cell::new(0.) };
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    static PREVIEW_RECT: Cell<Option<RECT>> = const { Cell::new(None) };
    static OFFSET: Cell<i32> = const { Cell::new(0) };
    static MAX_SCROLL: Cell<i32> = const { Cell::new(0) };
    static HOVER: Cell<Option<Action>> = const { Cell::new(None) };
    static UPDATE: Cell<bool> = const { Cell::new(false) };
    static MAXIMIZED: Cell<bool> = const { Cell::new(false) };
}

struct Caption {
    controls: i32,
    settings: i32,
    settings_width: i32,
    update: i32,
    update_width: i32,
}

impl Caption {
    fn new(width: i32) -> Self {
        let controls = width - BUTTON * 3;
        let settings_width = 36;
        let settings = controls - 12 - settings_width;
        let update_width = 30;
        Self {
            controls,
            settings,
            settings_width,
            update: settings - update_width - 4,
            update_width,
        }
    }

    fn action(&self, x: i32, y: i32, update: bool) -> Option<Action> {
        if !(0..HEIGHT).contains(&y) {
            return None;
        }
        if x >= self.controls {
            return match (x - self.controls) / BUTTON {
                0 => Some(Action::Minimize),
                1 => Some(Action::Maximize),
                2 => Some(Action::Close),
                _ => None,
            };
        }
        if (self.settings..self.settings + self.settings_width).contains(&x) {
            return Some(Action::Settings);
        }
        if update && (self.update..self.update + self.update_width).contains(&x) {
            return Some(Action::Update);
        }
        None
    }
}

pub(super) fn tabs_end(width: i32) -> i32 {
    let cap = Caption::new(width);
    if UPDATE.get() {
        cap.update
    } else {
        cap.settings
    }
}

unsafe fn action_at(hwnd: HWND, x: i32, y: i32, update: bool) -> Option<Action> {
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    Caption::new(bounds.right).action(x, y, update)
}

const REVEAL_TIMER: usize = 2;

fn wants_open(width: i32, x: i32, y: i32, open: bool) -> bool {
    if open {
        (width - 3 * BUTTON..width).contains(&x) && (0..HEIGHT).contains(&y)
    } else {
        (x - (width - BUTTON / 2)).abs() <= 9 && (y - HEIGHT / 2).abs() <= 9
    }
}

unsafe fn reveal(hwnd: HWND, open: bool) {
    if OPEN.replace(open) == open {
        return;
    }
    LAST_FRAME.set(Some(Instant::now()));
    SetTimer(hwnd, REVEAL_TIMER, 15, None);
}

unsafe fn animate(hwnd: HWND) {
    let now = Instant::now();
    let dt = LAST_FRAME
        .replace(Some(now))
        .map_or(0., |t| now.duration_since(t).as_secs_f32());
    let progress = (PROGRESS.get() + dt * if OPEN.get() { 6.25 } else { -7.5 }).clamp(0., 1.);
    PROGRESS.set(progress);
    if progress == 0. || progress == 1. {
        KillTimer(hwnd, REVEAL_TIMER);
        LAST_FRAME.set(None);
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    bounds.left = bounds.right - 3 * BUTTON;
    bounds.bottom = HEIGHT;
    InvalidateRect(hwnd, &bounds, 0);
}

unsafe fn hover(hwnd: HWND, next: Option<Action>) {
    let last = HOVER.replace(next);
    if last == next {
        return;
    }
    if last == Some(Action::Update) {
        PREVIEW_RECT.set(None);
        OFFSET.set(0);
        MAX_SCROLL.set(0);
    }
    if last.is_none() {
        let mut leave = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&mut leave);
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    if last != Some(Action::Update) && next != Some(Action::Update) {
        bounds.bottom = HEIGHT;
    }
    InvalidateRect(hwnd, &bounds, 0);
}

pub(super) unsafe fn paint(dc: HDC, w: i32, panel_open: bool, update: bool, downloading: bool) {
    UPDATE.set(update);
    let cap = Caption::new(w);
    let over = HOVER.get();
    let saved = SaveDC(dc);
    SetBkMode(dc, TRANSPARENT as i32);
    tabs::clear_hits();
    rect(dc, 0, 0, w, HEIGHT, 0x08080a);
    glyph::logo(dc, 21, HEIGHT / 2, 10, ORANGE);
    rect(dc, cap.controls - 6, 10, 1, 20, 0x343439);
    let body = font(21, true);
    let symbols = CreateFontW(
        -12,
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide("Segoe MDL2 Assets").as_ptr(),
    );
    SelectObject(dc, body);
    if update {
        let hot = over == Some(Action::Update) && !downloading;
        if hot {
            round(
                dc,
                cap.update,
                5,
                cap.update_width,
                30,
                7,
                0x163123,
                0x163123,
            );
        }
        if downloading {
            label(
                dc,
                cap.update,
                0,
                cap.update_width,
                HEIGHT,
                "…",
                0x52df89,
                true,
            );
        } else {
            glyph::update(
                dc,
                cap.update + cap.update_width / 2,
                HEIGHT / 2,
                11,
                if hot { 0x91ffb3 } else { 0x52df89 },
            );
        }
    }
    let hot = over == Some(Action::Settings);
    if hot || panel_open {
        round(dc, cap.settings + 2, 6, 32, 27, 7, 0x27272d, 0x27272d);
    }
    SelectObject(dc, symbols);
    let gear = CreateFontW(
        -19,
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        wide("Segoe MDL2 Assets").as_ptr(),
    );
    SelectObject(dc, gear);
    label(
        dc,
        cap.settings,
        0,
        cap.settings_width,
        HEIGHT,
        "\u{e713}",
        if panel_open {
            ORANGE
        } else if hot {
            INK
        } else {
            0xc8c8d0
        },
        true,
    );
    SelectObject(dc, symbols);
    DeleteObject(gear);
    // Keep the close target and neighboring controls fixed while revealing
    // the two window actions in the space occupied by the dots.
    let progress = PROGRESS.get();
    let ease = progress * progress * (3. - 2. * progress);
    let spread = (ease * (BUTTON / 2) as f32).round() as i32;
    let shade = 8 + (17. * ease) as u32;
    rect(
        dc,
        cap.controls,
        0,
        3 * BUTTON,
        HEIGHT,
        shade * 0x010101 + 2,
    );
    if ease < 0.5 {
        let brightness = (210. * (1. - 2. * ease)) as u32;
        let dots = brightness * 0x010101 + 8;
        for dx in [-7, 0, 7] {
            round(
                dc,
                cap.controls + BUTTON + dx - 2,
                HEIGHT / 2 - 2,
                4,
                4,
                2,
                dots,
                dots,
            );
        }
    }
    for (i, (action, symbol)) in [
        (Action::Minimize, "\u{e921}"),
        (
            Action::Maximize,
            if MAXIMIZED.get() {
                "\u{e923}"
            } else {
                "\u{e922}"
            },
        ),
        (Action::Close, "\u{e8bb}"),
    ]
    .into_iter()
    .enumerate()
    {
        if ease < 0.3 && action != Action::Close {
            continue;
        }
        let x = cap.controls + i as i32 * BUTTON;
        if over == Some(action) && (action == Action::Close || progress == 1.) {
            rect(
                dc,
                x,
                0,
                BUTTON,
                HEIGHT - 1,
                if action == Action::Close {
                    0xc42b1c
                } else {
                    0x2a2a2d
                },
            );
        }
        let (x, color) = if action == Action::Close {
            (x, INK)
        } else {
            let intensity = (25. + 220. * (ease - 0.3) / 0.7) as u32;
            (
                cap.controls + BUTTON / 2 + if i == 0 { -spread } else { spread },
                intensity * 0x010101,
            )
        };
        label(dc, x, 0, BUTTON, HEIGHT - 1, symbol, color, true);
    }
    RestoreDC(dc, saved);
    for f in [symbols, body] {
        DeleteObject(f);
    }
}

pub(super) fn over_preview(x: i32, y: i32) -> bool {
    PREVIEW_RECT
        .get()
        .is_some_and(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y))
}

pub(super) fn scroll_preview(delta: i32) -> bool {
    if HOVER.get() != Some(Action::Update) || PREVIEW_RECT.get().is_none() {
        return false;
    }
    OFFSET.set((OFFSET.get() - delta * 54).clamp(0, MAX_SCROLL.get()));
    true
}

impl App {
    pub(super) unsafe fn update_hint(&self, dc: HDC, w: i32, h: i32, top: i32) {
        PREVIEW_RECT.set(None);
        if HOVER.get() != Some(Action::Update) {
            return;
        }
        if let Some(message) = if self.downloading {
            Some("Downloading and verifying update…")
        } else {
            self.update_error.filter(|msg| *msg == self.notice)
        } {
            let width = 408.min(w - 16);
            let x = (Caption::new(w).update + 54 - width).max(8);
            let saved = SaveDC(dc);
            let face = font(15, false);
            SelectObject(dc, face);
            SetBkMode(dc, TRANSPARENT as i32);
            round(dc, x, HEIGHT + 4, width, 38, 8, 0x191a20, 0x3e4049);
            label(
                dc,
                x + 10,
                HEIGHT + 4,
                width - 20,
                38,
                message,
                if self.downloading { 0x73e5a0 } else { 0xffc094 },
                false,
            );
            RestoreDC(dc, saved);
            DeleteObject(face);
        } else if let Some(release) = &self.release {
            preview(dc, w, h, top, release.number, &release.notes);
        }
    }
}

unsafe fn preview(dc: HDC, w: i32, h: i32, top: i32, number: u64, notes: &str) {
    let width = 344.min(w - 16);
    let right = (Caption::new(w).update + 54).max(width + 8).min(w - 8);
    let x = right - width;
    let y = top + 4;
    let saved = SaveDC(dc);
    let body = font(15, false);
    let heading = font(16, true);
    SelectObject(dc, body);
    SetBkMode(dc, TRANSPARENT as i32);
    let mut text = wide(notes);
    let mut bounds = RECT {
        left: x + 14,
        right: right - 20,
        top: y + 40,
        bottom: y + 40,
    };
    let flags = DT_WORDBREAK | DT_NOPREFIX;
    let full = DrawTextW(dc, text.as_mut_ptr(), -1, &mut bounds, flags | DT_CALCRECT).max(20);
    let height = full.min((h - y - composer_height() - 66).clamp(36, 320));
    let max = full - height;
    MAX_SCROLL.set(max);
    let offset = OFFSET.get().min(max);
    OFFSET.set(offset);
    PREVIEW_RECT.set(Some(RECT {
        left: x,
        top: HEIGHT,
        right,
        bottom: y + height + 54,
    }));
    round(dc, x, y, width, height + 54, 10, 0x191a20, 0x3e4049);
    if max > 0 {
        let thumb = ((height as i64 * height as i64 / full as i64) as i32).max(14);
        let pos = (offset as i64 * (height - thumb) as i64 / max as i64) as i32;
        rect(dc, right - 10, y + 40, 3, height, 0x34353e);
        rect(dc, right - 10, y + 40 + pos, 3, thumb, 0x73e5a0);
    }
    let clip = SaveDC(dc);
    bounds.right = right - 20;
    IntersectClipRect(
        dc,
        bounds.left,
        bounds.top,
        bounds.right,
        bounds.top + height,
    );
    bounds.top -= offset;
    bounds.bottom = bounds.top + full;
    SetTextColor(dc, rgb(0xe2e3e9));
    DrawTextW(dc, text.as_mut_ptr(), -1, &mut bounds, flags);
    RestoreDC(dc, clip);
    SelectObject(dc, heading);
    label(
        dc,
        x + 14,
        y + 7,
        width - 28,
        26,
        &format!("What’s new in v0.2.{number}"),
        0x73e5a0,
        false,
    );
    RestoreDC(dc, saved);
    DeleteObject(body);
    DeleteObject(heading);
}

pub(super) unsafe fn click(hwnd: HWND, x: i32, y: i32, update: bool) -> u8 {
    let cmd = match action_at(hwnd, x, y, update) {
        Some(Action::Settings) => return 1,
        Some(Action::Update) => return 2,
        Some(action @ (Action::Minimize | Action::Maximize))
            if !OPEN.get() || PROGRESS.get() < 1. =>
        {
            // A direct tap on the dots should reveal, never activate a hidden control.
            reveal(hwnd, true);
            hover(hwnd, Some(action));
            return 0;
        }
        Some(Action::Minimize) => SC_MINIMIZE,
        Some(Action::Maximize) if IsZoomed(hwnd) != 0 => SC_RESTORE,
        Some(Action::Maximize) => SC_MAXIMIZE,
        Some(Action::Close) => SC_CLOSE,
        None => return 0,
    };
    // Defer window state changes until the caller has released its App borrow.
    PostMessageW(hwnd, WM_SYSCOMMAND, cmd as usize, 0);
    0
}

fn edge(x: i32, y: i32, width: i32, height: i32) -> Option<u32> {
    let side = if x < 5 {
        -1
    } else if x >= width - 5 {
        1
    } else {
        0
    };
    let vertical = if y < 4 {
        -1
    } else if y >= height - 5 {
        1
    } else {
        0
    };
    match (side, vertical) {
        (-1, -1) => Some(HTTOPLEFT),
        (1, -1) => Some(HTTOPRIGHT),
        (-1, 1) => Some(HTBOTTOMLEFT),
        (1, 1) => Some(HTBOTTOMRIGHT),
        (-1, 0) => Some(HTLEFT),
        (1, 0) => Some(HTRIGHT),
        (0, -1) => Some(HTTOP),
        (0, 1) => Some(HTBOTTOM),
        _ => None,
    }
}

pub(super) unsafe fn custom_frame(hwnd: HWND) {
    // Keep the system's default startup placement, then remove the caption
    // before showing the window. Otherwise Windows can paint it over the
    // client area during the native move loop even with WM_NCPAINT handled.
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    // WS_POPUP lets the system move a captionless top-level window.
    SetWindowLongW(hwnd, GWL_STYLE, ((style & !WS_CAPTION) | WS_POPUP) as i32);
    SetWindowPos(
        hwnd,
        null_mut(),
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

unsafe fn hit(hwnd: HWND, x: i32, y: i32) -> u32 {
    let mut point = POINT { x, y };
    ClientToScreen(hwnd, &mut point);
    let packed = point.x as u16 as usize | ((point.y as u16 as usize) << 16);
    SendMessageW(hwnd, WM_NCHITTEST, 0, packed as isize) as u32
}

pub(super) unsafe fn check_tab_hits(hwnd: HWND, width: i32) {
    // One short channel is open in the offline self-test.
    assert_eq!(hit(hwnd, 70, 20), HTCLIENT);
    assert_eq!(hit(hwnd, 170, 20), HTCLIENT);
    assert_eq!(hit(hwnd, 230, 20), HTCAPTION);
    assert_eq!(hit(hwnd, tabs_end(width) - 18, 20), HTCAPTION);
    assert_eq!(hit(hwnd, width - 126, 20), HTCLIENT);
    assert_eq!(hit(hwnd, width - 48, 20), HTCLIENT);
    assert_eq!(hit(hwnd, width - 16, 20), HTCLIENT);
}

pub(super) unsafe fn check_frame(hwnd: HWND) {
    let mut original = RECT::default();
    GetWindowRect(hwnd, &mut original);
    for delta in [16, 0] {
        SetWindowPos(
            hwnd,
            null_mut(),
            original.left + delta,
            original.top + delta,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        assert_eq!(style & WS_CAPTION, 0);
        assert_ne!(style & WS_POPUP, 0);
        let controls = WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
        assert_eq!(style & controls, controls);
        let mut window = RECT::default();
        let mut client = RECT::default();
        GetWindowRect(hwnd, &mut window);
        GetClientRect(hwnd, &mut client);
        assert_eq!(client.right, window.right - window.left);
        assert_eq!(client.bottom, window.bottom - window.top);
        assert_eq!(hit(hwnd, 120, 16), HTCAPTION);
        assert_eq!(hit(hwnd, client.right - 20, 16), HTCLIENT);
        assert_eq!(hit(hwnd, 1, 100), HTLEFT);
    }
}

pub(super) unsafe fn message(hwnd: HWND, m: u32, w: usize, l: isize) -> Option<isize> {
    match m {
        WM_NCLBUTTONDBLCLK if w == HTCAPTION as usize => {
            let cmd = if IsZoomed(hwnd) != 0 {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            };
            PostMessageW(hwnd, WM_SYSCOMMAND, cmd as usize, 0);
            return Some(0);
        }
        WM_NCCALCSIZE | WM_NCPAINT => return Some(0),
        WM_NCACTIVATE => return Some(DefWindowProcW(hwnd, m, w, -1)),
        WM_SIZE => MAXIMIZED.set(w == SIZE_MAXIMIZED as usize),
        WM_GETMINMAXINFO => {
            let target = &mut *(l as *mut MINMAXINFO);
            target.ptMinTrackSize = POINT { x: 480, y: 320 };
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                let area = info.rcWork;
                target.ptMaxPosition = POINT {
                    x: area.left - info.rcMonitor.left,
                    y: area.top - info.rcMonitor.top,
                };
                target.ptMaxSize = POINT {
                    x: area.right - area.left,
                    y: area.bottom - area.top,
                };
            }
            return Some(0);
        }
        WM_NCHITTEST => {
            let mut p = POINT {
                x: l as i16 as i32,
                y: (l >> 16) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut p);
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            if IsZoomed(hwnd) == 0
                && let Some(hit) = edge(p.x, p.y, r.right, r.bottom)
            {
                return Some(hit as isize);
            }
            let drag = p.y < HEIGHT
                && !tabs::client_hit(p.x, p.y)
                && Caption::new(r.right)
                    .action(p.x, p.y, UPDATE.get())
                    .is_none();
            return Some(if drag { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_TIMER if w == REVEAL_TIMER => {
            animate(hwnd);
            return Some(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
            let mut bounds = RECT::default();
            GetClientRect(hwnd, &mut bounds);
            reveal(hwnd, wants_open(bounds.right, x, y, OPEN.get()));
            if !over_preview(x, y) {
                hover(hwnd, action_at(hwnd, x, y, UPDATE.get()));
            }
        }
        WM_MOUSELEAVE | WM_NCMOUSEMOVE => {
            reveal(hwnd, false);
            hover(hwnd, None);
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_preview_fits_the_narrow_header() {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateBitmap(480, 240, 1, 32, null());
            let old = SelectObject(dc, bitmap);
            rect(dc, 0, 0, 480, 240, BG);
            HOVER.set(None);
            paint(dc, 480, false, true, false);
            let cap = Caption::new(480);
            let center = cap.update + cap.update_width / 2;
            for x in center - 2..center + 2 {
                assert_eq!(GetPixel(dc, x, HEIGHT / 2 + 4), rgb(0x52df89));
            }
            HOVER.set(Some(Action::Update));
            paint(dc, 480, false, true, false);
            assert_eq!(GetPixel(dc, center, HEIGHT / 2), rgb(0x91ffb3));
            preview(
                dc,
                480,
                320,
                44,
                52,
                "• Preview updates by hovering over the green arrow and remove the signal bars",
            );
            assert_eq!(GetPixel(dc, 16, 60), rgb(0x191a20));
            assert_eq!(GetPixel(dc, 420, 60), rgb(BG));
            assert_eq!(GetPixel(dc, 16, 220), rgb(BG));
            preview(dc, 480, 320, 44, 55, &"Example update line\n".repeat(30));
            assert!(over_preview(200, 100));
            assert!(scroll_preview(-1));
            assert_eq!(OFFSET.get(), 54);
            assert!(scroll_preview(1));
            assert_eq!(OFFSET.get(), 0);
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
        }
    }

    #[test]
    fn reveal_controls_without_moving_settings_or_close() {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateBitmap(480, HEIGHT, 1, 32, null());
            let old = SelectObject(dc, bitmap);
            let c = Caption::new(480);
            assert!(!wants_open(480, 416, 20, false));
            assert!(!wants_open(480, 452, 20, false));
            assert!(wants_open(480, 464, 20, false));
            assert!(wants_open(480, 400, 20, true));
            assert!(!wants_open(480, 380, 20, true));
            for progress in [0., 0.35, 0.7, 1., 0.] {
                PROGRESS.set(progress);
                paint(dc, 480, false, true, false);
                assert_eq!(
                    GetPixel(dc, c.controls + BUTTON, HEIGHT / 2) == rgb(0xd2d2da),
                    progress == 0.
                );
                assert_eq!(c.action(464, 20, true), Some(Action::Close));
                assert_eq!(c.action(354, 20, true), Some(Action::Settings));
                assert_eq!(c.action(317, 20, true), Some(Action::Update));
                assert_eq!(c.action(317, 20, false), None);
            }
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
        }
    }

    #[test]
    fn chrome_controls_and_edges() {
        for w in [480, 722, 1440] {
            {
                let c = Caption::new(w);
                assert!(c.update >= if w < 520 { 124 } else { 138 });
                assert_eq!(c.action(60, 16, true), None);
                assert_eq!(c.action(c.update + 15, 16, false), None);
                assert_eq!(c.action(c.update + 15, 16, true), Some(Action::Update));
                assert_eq!(c.action(c.settings + 12, 16, true), Some(Action::Settings));
                assert_eq!(c.action(w - 80, 16, false), Some(Action::Minimize));
                assert_eq!(c.action(w - 48, 16, false), Some(Action::Maximize));
                assert_eq!(c.action(w - 22, 16, false), Some(Action::Close));
                assert_eq!(c.action(w - 22, HEIGHT, false), None);
            }
            assert_eq!(edge(w - 2, 2, w, 320), Some(HTTOPRIGHT));
            assert_eq!(edge(1, 318, w, 320), Some(HTBOTTOMLEFT));
            assert_eq!(edge(16, 10, w, 320), None);
        }
    }
}
