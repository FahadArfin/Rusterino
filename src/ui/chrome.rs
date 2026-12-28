//! Native caption with client-drawn controls. The draggable area uses normal
//! nonclient hit testing so Windows retains snapping and double-click handling.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;

const HEIGHT: i32 = 32;
const BUTTON: i32 = 44;
const INK: u32 = 0xf6f5f5;
const ORANGE: u32 = 0xff813b;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Account,
    Update,
    Minimize,
    Maximize,
    Close,
}

// Rusterino has one top-level window on its UI thread. Keep hit-test state
// separate from App so synchronous native messages never alias a paint borrow.
thread_local! {
    static HOVER: Cell<Option<Action>> = const { Cell::new(None) };
    static UPDATE: Cell<bool> = const { Cell::new(false) };
    static SIGNED_IN: Cell<bool> = const { Cell::new(false) };
    static MAXIMIZED: Cell<bool> = const { Cell::new(false) };
}

struct Caption {
    controls: i32,
    account: i32,
    account_width: i32,
    update: i32,
    update_width: i32,
}

impl Caption {
    fn new(width: i32, signed_in: bool) -> Self {
        let controls = width - BUTTON * 3;
        let account_width = if signed_in { 102 } else { 88 };
        let account = controls - 26 - account_width;
        let update_width = if width < 520 { 80 } else { 94 };
        Self {
            controls,
            account,
            account_width,
            update: account - update_width - 8,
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
        if (self.account..self.account + self.account_width).contains(&x) {
            return Some(Action::Account);
        }
        if update && (self.update..self.update + self.update_width).contains(&x) {
            return Some(Action::Update);
        }
        None
    }
}

unsafe fn action_at(hwnd: HWND, x: i32, y: i32, update: bool) -> Option<Action> {
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    Caption::new(bounds.right, SIGNED_IN.get()).action(x, y, update)
}

unsafe fn hover(hwnd: HWND, next: Option<Action>) {
    let last = HOVER.replace(next);
    if last == next {
        return;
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
    bounds.bottom = HEIGHT;
    InvalidateRect(hwnd, &bounds, 0);
}

pub(super) unsafe fn paint(dc: HDC, w: i32, signed_in: bool, update: bool, downloading: bool) {
    UPDATE.set(update);
    SIGNED_IN.set(signed_in);
    let cap = Caption::new(w, signed_in);
    let over = HOVER.get();
    let saved = SaveDC(dc);
    SetBkMode(dc, TRANSPARENT as i32);
    rect(dc, 0, 0, w, HEIGHT, 0x0b0b0d);
    rect(dc, 0, HEIGHT - 1, w, 1, 0x363638);
    let logo_x = if w < 520 { 16 } else { 30 };
    glyph::logo(dc, logo_x, 15, 10, ORANGE);
    let title = font(17, true);
    let body = font(14, false);
    let symbols = CreateFontW(
        -14,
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
    SelectObject(dc, title);
    label(dc, logo_x + 18, 0, 90, HEIGHT - 1, "Rusterino", INK, false);
    SelectObject(dc, body);
    if update {
        let hot = over == Some(Action::Update) && !downloading;
        round(
            dc,
            cap.update,
            3,
            cap.update_width,
            25,
            8,
            if hot { 0x532713 } else { 0x331b10 },
            0x984a22,
        );
        label(
            dc,
            cap.update,
            3,
            cap.update_width,
            24,
            if downloading { "Updating…" } else { "Update" },
            0xffbc95,
            true,
        );
    }
    let hot = over == Some(Action::Account);
    round(
        dc,
        cap.account,
        3,
        cap.account_width,
        25,
        8,
        if hot { 0x2a2a2e } else { 0x151517 },
        if hot { 0x68686c } else { 0x424245 },
    );
    label(
        dc,
        cap.account + 32,
        3,
        cap.account_width - 36,
        24,
        if signed_in { "Accounts" } else { "Sign in" },
        INK,
        false,
    );
    rect(dc, cap.controls - 10, 6, 1, 19, 0x48484a);
    glyph::user(dc, cap.account + 18, 15, 9, INK);
    SelectObject(dc, symbols);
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
        let x = cap.controls + i as i32 * BUTTON;
        if over == Some(action) {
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
        label(dc, x, 0, BUTTON, HEIGHT - 1, symbol, INK, true);
    }
    RestoreDC(dc, saved);
    for f in [symbols, body, title] {
        DeleteObject(f);
    }
}

pub(super) unsafe fn click(hwnd: HWND, x: i32, y: i32, update: bool) -> u8 {
    let cmd = match action_at(hwnd, x, y, update) {
        Some(Action::Account) => return 1,
        Some(Action::Update) => return 2,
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

pub(super) unsafe fn message(hwnd: HWND, m: u32, w: usize, l: isize) -> Option<isize> {
    match m {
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
                && Caption::new(r.right, SIGNED_IN.get())
                    .action(p.x, p.y, UPDATE.get())
                    .is_none();
            return Some(if drag { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_MOUSEMOVE => hover(
            hwnd,
            action_at(hwnd, l as i16 as i32, (l >> 16) as i16 as i32, UPDATE.get()),
        ),
        WM_MOUSELEAVE | WM_NCMOUSEMOVE => hover(hwnd, None),
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chrome_controls_and_edges() {
        for w in [480, 722, 1440] {
            for signed_in in [true, false] {
                let c = Caption::new(w, signed_in);
                assert!(c.update >= if w < 520 { 124 } else { 138 });
                assert_eq!(c.action(60, 16, true), None);
                assert_eq!(c.action(c.update + 15, 16, false), None);
                assert_eq!(c.action(c.update + 15, 16, true), Some(Action::Update));
                assert_eq!(c.action(c.account + 12, 16, true), Some(Action::Account));
                assert_eq!(c.action(w - 110, 16, false), Some(Action::Minimize));
                assert_eq!(c.action(w - 66, 16, false), Some(Action::Maximize));
                assert_eq!(c.action(w - 22, 16, false), Some(Action::Close));
                assert_eq!(c.action(w - 22, HEIGHT, false), None);
            }
            assert_eq!(edge(w - 2, 2, w, 320), Some(HTTOPRIGHT));
            assert_eq!(edge(1, 318, w, 320), Some(HTBOTTOMLEFT));
            assert_eq!(edge(16, 10, w, 320), None);
        }
    }
}
