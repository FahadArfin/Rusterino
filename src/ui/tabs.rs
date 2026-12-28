use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Select(usize),
    Add,
    More,
    Status,
    None,
}

const TOP: i32 = 44;
const HEIGHT: i32 = 35;
const CY: i32 = TOP + HEIGHT / 2;
const BUTTON: i32 = 36;
const GAP: i32 = 9;
const LEFT: i32 = 14;
const RIGHT: i32 = 10;
const ACTIVE_MIN: i32 = 206;
const OTHER_MIN: i32 = 88;
const PEACH: u32 = 0xffba95;
const INK: u32 = 0xffefe6;

// Compute the same strip for both drawing and pointer input. Reserve space
// for unread counts even at zero so a live feed cannot move click targets.
fn layout(w: i32, names: &[usize], active: usize, mut place: impl FnMut(Action, i32, i32)) {
    let mut x = LEFT;
    if names.is_empty() {
        place(Action::Add, x, BUTTON);
        return;
    }
    let active = active.min(names.len() - 1);
    let status = w - RIGHT - BUTTON;
    let mut budget = status - LEFT - BUTTON - 2 * GAP;
    let capacity = |space: i32| 1 + ((space - ACTIVE_MIN).max(0) / (OTHER_MIN + GAP)) as usize;
    let overflow = capacity(budget) < names.len();
    if overflow {
        budget -= BUTTON + GAP;
    }
    let count = capacity(budget).min(names.len());
    let start = active.saturating_sub(count / 2).min(names.len() - count);
    let visible = &names[start..start + count];
    // Spend the remaining pixels on longer labels, without ever taking
    // space away from the active room's stream metrics.
    let mut extra = (budget - ACTIVE_MIN - (count as i32 - 1) * (OTHER_MIN + GAP)).max(0);
    let preferred = |i: usize, len: usize| {
        let base = if i == active {
            282 - ACTIVE_MIN
        } else {
            132 - OTHER_MIN
        };
        base + 9 * len.saturating_sub(3).min(12) as i32
    };
    let mut wanted: i32 = visible
        .iter()
        .enumerate()
        .map(|(i, &len)| preferred(start + i, len))
        .sum();
    extra = extra.min(wanted);
    for (i, &len) in visible.iter().enumerate() {
        let index = start + i;
        let wish = preferred(index, len);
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
        *len = room.name.chars().count();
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

unsafe fn selected(dc: HDC, x: i32, width: i32, r: &Room, small: HFONT, detail: HFONT) {
    round(dc, x, TOP, width, HEIGHT, 10, 0x411e11, 0xff843a);
    let compact = width < 271;
    let icon_x = if compact { 17 } else { 25 };
    let text_x = if compact { 32 } else { 46 };
    let divider = x + width - if compact { 136 } else { 183 };
    glyph::platform_tinted(
        dc,
        x + icon_x,
        CY,
        if compact { 9 } else { 11 },
        r.site,
        PEACH,
    );
    SelectObject(dc, small);
    label(
        dc,
        x + text_x,
        TOP,
        divider - x - text_x - 4,
        HEIGHT,
        &r.name,
        PEACH,
        false,
    );
    rect(dc, divider, CY - 8, 1, 16, 0x734731);
    SelectObject(dc, detail);
    let view = r
        .metrics
        .viewers
        .map(crate::metrics::compact)
        .unwrap_or_else(|| "—".into());
    let chat = if r.metrics.chatters_capped {
        if r.metrics.chatters >= 1_000 {
            format!("{}k+", r.metrics.chatters / 1_000)
        } else {
            format!("{}+", r.metrics.chatters)
        }
    } else {
        crate::metrics::compact(r.metrics.chatters as u64)
    };
    let group = if compact { 66 } else { 83 };
    let eye = divider + if compact { 14 } else { 26 };
    let rad = if compact { 8 } else { 10 };
    glyph::eye(dc, eye, CY, rad, 0xff5252);
    glyph::people(dc, eye + group, CY, rad, INK);
    let gap = if compact { 11 } else { 16 };
    label(
        dc,
        eye + gap,
        TOP,
        group - gap - rad - 2,
        HEIGHT,
        &view,
        INK,
        false,
    );
    let chat_x = eye + group + gap;
    label(
        dc,
        chat_x,
        TOP,
        x + width - chat_x - 4,
        HEIGHT,
        &chat,
        INK,
        false,
    );
}

unsafe fn inactive(dc: HDC, x: i32, width: i32, r: &Room, small: HFONT, detail: HFONT) {
    round(dc, x, TOP, width, HEIGHT, 10, 0x19191b, 0x39393c);
    let compact = width < 131;
    let (cx, text_x) = if compact { (16, 31) } else { (24, 46) };
    glyph::platform(dc, x + cx, CY, if compact { 9 } else { 11 }, r.site);
    let mut right = x + width - 9;
    if r.unread > 0 {
        if compact {
            // A dot leaves more of the channel name readable in narrow windows.
            round(dc, right - 5, CY - 3, 6, 6, 3, 0xe3dfda, 0xe3dfda);
            right -= 9;
        } else {
            let unread = if r.unread > 999 {
                "999+".into()
            } else {
                r.unread.to_string()
            };
            SelectObject(dc, detail);
            let count_w = if r.unread > 999 { 42 } else { 34 };
            label(
                dc,
                right - count_w - 2,
                TOP,
                count_w,
                HEIGHT,
                &unread,
                0xb9b6b5,
                true,
            );
            right -= count_w + 6;
        }
    }
    SelectObject(dc, small);
    label(
        dc,
        x + text_x,
        TOP,
        right - x - text_x,
        HEIGHT,
        &r.name,
        0xf7f6f5,
        false,
    );
}

pub(super) unsafe fn paint(dc: HDC, w: i32, rooms: &[Room], active: usize, small: HFONT) {
    let detail = font(16, false);
    let old = SelectObject(dc, small);
    strip(w, rooms, active, |action, x, width| {
        let cx = x + width / 2;
        match action {
            Action::Select(i) if i == active => selected(dc, x, width, &rooms[i], small, detail),
            Action::Select(i) => inactive(dc, x, width, &rooms[i], small, detail),
            Action::Add | Action::More => {
                round(dc, x, TOP, width, HEIGHT, 10, 0x111113, 0x343437);
                if action == Action::Add {
                    glyph::plus(dc, cx, CY, 9, 0xf3f1ef);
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
    SelectObject(dc, old);
    DeleteObject(detail);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_size() {
        let mut strip = Vec::new();
        layout(722, &[3, 7, 3], 2, |a, x, w| strip.push((a, x, w)));
        assert_eq!(
            strip,
            [
                (Action::Select(0), 14, 132),
                (Action::Select(1), 155, 168),
                (Action::Select(2), 332, 282),
                (Action::Add, 623, 36),
                (Action::Status, 676, 36),
            ]
        );
    }

    #[test]
    fn selected_room_and_controls_fit() {
        for w in [450, 464, 480, 600, 722, 930, 1600, 3000] {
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
