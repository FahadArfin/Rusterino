use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Select(usize),
    Add,
    More,
    Status,
    None,
}

const TOP: i32 = 4;
const HEIGHT: i32 = chrome::HEIGHT - TOP;
const SELECTED: u32 = 0x22232a;
const CY: i32 = TOP + HEIGHT / 2;
const BUTTON: i32 = 36;
const GAP: i32 = 8;
const LEFT: i32 = 42;
const ACTIVE_MIN: i32 = 88;
const OTHER_MIN: i32 = 88;

// WM_NCHITTEST runs inside the window procedure, including during paint.
// Snapshot only the clickable spans so empty caption space stays draggable.
thread_local! {
    static HITS: std::cell::Cell<[(i32, i32); 11]> = const { std::cell::Cell::new([(0, 0); 11]) };
}
pub(super) fn clear_hits() {
    HITS.set([(0, 0); 11]);
}
pub(super) fn client_hit(x: i32, y: i32) -> bool {
    (TOP..chrome::HEIGHT).contains(&y) && HITS.get().iter().any(|&(l, r)| (l..r).contains(&x))
}

// Hover details have no effect on the layout or click targets.
fn layout(w: i32, names: &[usize], active: usize, mut place: impl FnMut(Action, i32, i32)) {
    let mut x = LEFT;
    if names.is_empty() {
        place(Action::Add, x, BUTTON);
        return;
    }
    let active = active.min(names.len() - 1);
    let status = chrome::tabs_end(w) - BUTTON;
    let mut budget = status - LEFT - BUTTON - 2 * GAP;
    // Preserve a usable drag gap even when many channels are open.
    budget -= (budget - ACTIVE_MIN - BUTTON - GAP).clamp(0, 36);
    let capacity = |space: i32| 1 + ((space - ACTIVE_MIN).max(0) / (OTHER_MIN + GAP)) as usize;
    let overflow = capacity(budget) < names.len();
    if overflow {
        budget -= BUTTON + GAP;
    }
    let count = capacity(budget).min(names.len());
    let start = active.saturating_sub(count / 2).min(names.len() - count);
    let visible = &names[start..start + count];
    let mut extra = (budget - ACTIVE_MIN - (count as i32 - 1) * (OTHER_MIN + GAP)).max(0);
    let preferred = |len: usize| 8 + 9 * len.saturating_sub(3).min(12) as i32;
    let mut wanted: i32 = visible.iter().map(|&len| preferred(len)).sum();
    extra = extra.min(wanted);
    for (i, &len) in visible.iter().enumerate() {
        let index = start + i;
        let wish = preferred(len);
        let share = extra * wish / wanted;
        let width = if index == active {
            ACTIVE_MIN.min(budget.max(0))
        } else {
            OTHER_MIN
        } + share;
        place(Action::Select(index), x, width);
        x += width + GAP;
        wanted -= wish;
        extra -= share;
    }
    if overflow {
        place(Action::More, x, BUTTON);
        x += BUTTON + GAP;
    }
    place(Action::Add, x, BUTTON);
    place(Action::Status, status, BUTTON);
}

fn strip(w: i32, rooms: &[Room], active: usize, place: impl FnMut(Action, i32, i32)) {
    // The desktop limits open channels to eight. Keep the hot path on stack.
    let mut lengths = [0; 8];
    for (len, room) in lengths.iter_mut().zip(rooms) {
        *len = room.title().chars().count();
    }
    layout(w, &lengths[..rooms.len().min(lengths.len())], active, place)
}

pub(super) fn hit(w: i32, rooms: &[Room], active: usize, x: i32) -> Action {
    let mut hit = Action::None;
    strip(w, rooms, active, |action, left, width| {
        if (left..left + width).contains(&x) {
            hit = action
        }
    });
    hit
}

pub(super) fn hover(w: i32, rooms: &[Room], active: usize, x: i32, y: i32) -> Action {
    if (TOP..TOP + HEIGHT).contains(&y) {
        hit(w, rooms, active, x)
    } else {
        Action::None
    }
}

unsafe fn tab(dc: HDC, x: i32, width: i32, r: &Room, active: bool, hot: bool) {
    if active {
        round(dc, x, TOP, width, HEIGHT, 9, SELECTED, SELECTED);
        // Square off the lower corners, then flare into the shared baseline.
        let bottom = TOP + HEIGHT;
        rect(dc, x, bottom - 10, width, 10, SELECTED);
        for (height, outset) in [(5, 1), (3, 2), (2, 3), (1, 5)] {
            rect(
                dc,
                x - outset,
                bottom - height,
                width + 2 * outset,
                height,
                SELECTED,
            );
        }
    } else if hot {
        round(dc, x, TOP, width, HEIGHT - 2, 9, 0x27282e, 0x27282e);
    }
    glyph::platform(dc, x + 18, CY + 1, 9, r.site);
    label(
        dc,
        x + 33,
        TOP + 1,
        width - 45,
        HEIGHT,
        r.title(),
        if active || hot { WHITE } else { 0xc6c8d1 },
        false,
    );
    if r.sources().any(|s| s.metrics.viewers.is_some()) {
        round(dc, x + width - 11, TOP + 5, 7, 7, 4, 0xff363d, 0xff363d);
    }
}

pub(super) unsafe fn details(dc: HDC, w: i32, rooms: &[Room], active: usize) {
    let Some(r) = rooms.get(active) else { return };
    let mut left = 0;
    strip(w, rooms, active, |a, x, _| {
        if a == Action::Select(active) {
            left = x
        }
    });
    let detail = font(15, false);
    let old = SelectObject(dc, detail);
    let view = r
        .metrics
        .viewers
        .map(crate::metrics::compact)
        .unwrap_or_else(|| "—".into());
    let chat = if r.metrics.chatters_capped {
        format!("{}k+", r.metrics.chatters / 1000)
    } else {
        crate::metrics::compact(r.metrics.chatters as u64)
    };
    let measure = |s: &str| {
        let mut size = SIZE::default();
        GetTextExtentPoint32W(
            dc,
            wide(s).as_ptr(),
            s.encode_utf16().count() as i32,
            &mut size,
        );
        size.cx
    };
    let (v, c) = (measure(&view), measure(&chat));
    let width = 67 + v + c;
    let x = left.min(w - width - 6);
    let y = TOP + HEIGHT + 3;
    round(dc, x, y, width, 29, 8, 0x212125, 0x45454a);
    glyph::eye(dc, x + 17, y + 14, 8, 0xff5252);
    label(dc, x + 29, y, v + 2, 29, &view, WHITE, false);
    glyph::people(dc, x + 47 + v, y + 14, 8, WHITE);
    label(dc, x + 59 + v, y, c + 2, 29, &chat, WHITE, false);
    SelectObject(dc, old);
    DeleteObject(detail);
}

pub(super) unsafe fn paint(
    dc: HDC,
    w: i32,
    rooms: &[Room],
    active: usize,
    small: HFONT,
    hover: Action,
) {
    let old = SelectObject(dc, small);
    let mut hits = [(0, 0); 11];
    let mut count = 0;
    let mut previous_idle = false;
    strip(w, rooms, active, |action, x, width| {
        hits[count] = (x, x + width);
        count += 1;
        let cx = x + width / 2;
        match action {
            Action::Select(i) => {
                let idle = i != active && hover != action;
                if previous_idle && idle {
                    rect(dc, x - (GAP + 1) / 2, CY - 9, 1, 18, 0x45454a);
                }
                tab(dc, x, width, &rooms[i], i == active, hover == action);
                previous_idle = idle;
            }
            Action::Add | Action::More => {
                if hover == action {
                    round(dc, cx - 15, CY - 15, 30, 30, 15, 0x2b2c32, 0x2b2c32);
                }
                if action == Action::Add {
                    glyph::plus(
                        dc,
                        cx,
                        CY,
                        8,
                        if hover == action { WHITE } else { 0xc6c8d1 },
                    );
                } else {
                    for dx in [-7, 0, 7] {
                        round(dc, cx + dx - 2, CY - 2, 4, 4, 2, 0xd7d5d3, 0xd7d5d3)
                    }
                }
            }
            Action::Status => {
                let connected = rooms.get(active).is_some_and(|r| {
                    r.status.starts_with("Connected") || r.status.starts_with("Recent")
                });
                glyph::signal(dc, cx, CY, 10, if connected { 0xbcb9b8 } else { 0x747275 });
                if !connected {
                    rect(dc, cx - 9, CY + 11, 18, 2, 0xff8952)
                }
            }
            Action::None => {}
        }
    });
    HITS.set(hits);
    SelectObject(dc, old);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_selected_tab_reaches_chat_edge() {
        let rooms = ["xqc", "caseoh_"].map(|name| {
            Room::with_channels(
                Site::Twitch,
                name.into(),
                sync_channel(1).0,
                sync_channel(1).1,
            )
        });
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateBitmap(740, 94, 1, 32, null());
            let old = SelectObject(dc, bitmap);
            let small = font(15, false);
            for active in 0..2 {
                rect(dc, 0, 0, 740, 94, BG);
                chrome::paint(dc, 740, false, false, false);
                paint(dc, 740, &rooms, active, small, Action::None);
                assert!(!client_hit(420, CY));
                strip(740, &rooms, active, |action, x, width| {
                    if let Action::Select(i) = action {
                        let center = x + width / 2;
                        assert!(client_hit(center, CY));
                        let expected = if i == active { SELECTED } else { 0x08080a };
                        assert_eq!(GetPixel(dc, center, TOP + HEIGHT - 1), rgb(expected));
                        assert_eq!(GetPixel(dc, center, TOP + HEIGHT), rgb(BG));
                    }
                });
            }
            chrome::paint(dc, 480, false, true, false);
            paint(dc, 480, &rooms, 1, small, Action::None);
            assert!(client_hit(chrome::tabs_end(480) - 18, CY));
            assert!(!client_hit(chrome::tabs_end(480) + 10, CY));
            assert!(!client_hit(223, CY));
            SelectObject(dc, old);
            DeleteObject(small);
            DeleteObject(bitmap);
            DeleteDC(dc);
        }
    }

    #[test]
    fn reference_size() {
        let mut strip = Vec::new();
        layout(722, &[3, 7, 3], 2, |a, x, w| strip.push((a, x, w)));
        assert_eq!(
            strip,
            [
                (Action::Select(0), 42, 96),
                (Action::Select(1), 146, 132),
                (Action::Select(2), 286, 96),
                (Action::Add, 390, 36),
                (Action::Status, 542, 36),
            ]
        );
    }

    #[test]
    fn selected_room_and_controls_fit() {
        for w in [480, 600, 722, 930, 1600, 3000] {
            for count in 0..=8 {
                for active in 0..count.max(1) {
                    let mut edge = 0;
                    let mut actions = Vec::new();
                    layout(
                        w,
                        &[3, 7, 3, 44, 1, 12, 16, 20][..count],
                        active,
                        |a, x, width| {
                            assert!(x >= edge && width > 0 && x + width <= w);
                            if a == Action::Select(active) {
                                assert!(width >= ACTIVE_MIN);
                            }
                            edge = x + width;
                            actions.push(a);
                        },
                    );
                    assert!(actions.contains(&Action::Add));
                    assert_eq!(actions.contains(&Action::Status), count > 0);
                    assert_eq!(actions.contains(&Action::Select(active)), count > 0);
                    let shown = actions
                        .iter()
                        .filter(|a| matches!(a, Action::Select(_)))
                        .count();
                    assert_eq!(actions.contains(&Action::More), shown < count);
                }
            }
        }
    }
}
