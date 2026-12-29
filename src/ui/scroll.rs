use super::*;
use std::time::Duration;

pub(super) const BANNER: i32 = 34;

pub(super) unsafe fn shade(dc: HDC, top: i32, w: i32, hot: bool) {
    tint(
        dc,
        top,
        w,
        BANNER,
        if hot { 0x202128 } else { 0x080809 },
        222,
    );
}

pub(super) unsafe fn tint(dc: HDC, top: i32, w: i32, height: i32, color: u32, alpha: u8) {
    let src = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, 1, 1);
    let old = SelectObject(src, bitmap);
    rect(src, 0, 0, 1, 1, color);
    if AlphaBlend(
        dc,
        0,
        top,
        w,
        height,
        src,
        0,
        0,
        1,
        1,
        BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: 0,
        },
    ) == 0
        && alpha == 222
    {
        rect(dc, 0, top, w, height, color);
    }
    SelectObject(src, old);
    DeleteObject(bitmap);
    DeleteDC(src);
}

pub(super) unsafe fn check(a: &mut App, w: i32, h: i32) {
    a.pointer = None;
    a.notice.clear();
    let dc = GetDC(a.hw);
    a.scroll(3);
    a.paint(dc, w, h);
    assert!(a.rooms[a.active].scroll.paused());
    a.click(w / 2, h - COMPOSER_HEIGHT - BANNER / 2);
    assert!(a.rooms[a.active].scroll.moving());
    a.scroll(3);
    assert!(a.rooms[a.active].scroll.paused());
    // Shift+End belongs to the editor. Plain End resumes a paused chat.
    SetFocus(a.input);
    if GetFocus() == a.input {
        assert!(!a.key_with_modifiers(VK_END as u32, false, true));
        assert!(a.rooms[a.active].scroll.paused());
    }
    assert!(a.key(VK_END as u32));
    assert!(a.rooms[a.active].scroll.moving());
    ReleaseDC(a.hw, dc);
}

#[derive(Default)]
pub(super) struct Scroll {
    pub offset: f32,
    anchor: u64,
    pub target: Option<u64>,
    hold: Option<(Instant, Duration)>,
    auto_return: bool,
    // The deadline stays fixed even when more messages arrive during the return.
    motion: Option<(Instant, Instant)>,
}
impl Scroll {
    pub fn moving(&self) -> bool {
        self.motion.is_some()
    }
    pub fn paused(&self) -> bool {
        self.offset > 0. && !self.moving() && self.hold.is_none()
    }
    pub fn automatic(&self) -> bool {
        self.hold.is_some() || self.auto_return
    }
    pub fn hold(&mut self, count: usize, ms: u64, hover: bool, now: Instant) {
        self.offset = count as f32;
        self.hold = Some((now, Duration::from_millis(if hover { 0 } else { ms })));
    }
    pub fn progress(&self, now: Instant) -> Option<f32> {
        let (start, duration) = self.hold?;
        if duration.is_zero() {
            return Some(1.);
        }
        if duration < Duration::from_millis(300) {
            return None;
        }
        Some(
            (1. - now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32())
                .max(0.),
        )
    }
    pub fn release_if_due(&mut self, now: Instant, hover: bool) -> bool {
        let Some((start, duration)) = self.hold else {
            return false;
        };
        if hover {
            self.hold = Some((start, Duration::ZERO));
        } else if now >= start + duration {
            self.resume(now);
        }
        true
    }
    pub fn resume(&mut self, now: Instant) {
        if let Some((_, duration)) = self.hold.take() {
            let ms = if !duration.is_zero() && duration.as_millis() < 300 {
                140
            } else {
                300
            };
            self.motion = Some((now, now + Duration::from_millis(ms)));
            self.auto_return = true;
        } else if self.paused() {
            let duration = Duration::from_millis(240 + (self.offset.sqrt() * 38.).min(390.) as u64);
            self.motion = Some((now, now + duration));
        }
    }
    fn advance(&mut self, now: Instant) {
        if let Some((last, end)) = self.motion {
            if now >= end {
                *self = Self::default();
                return;
            }
            let remaining = (end - now).as_secs_f32() / (end - last).as_secs_f32();
            self.offset *= remaining.powi(2);
            self.motion = Some((now, end));
        }
    }
}

impl Room {
    pub(super) fn scroll_by(&mut self, delta: i32, now: Instant) {
        let len = self.visible_len();
        // Leave a row above the translucent banner at the start of history.
        let max = len.saturating_sub(if len > 2 { 2 } else { 1 }) as f32;
        let next = (self.scroll.offset.ceil() + delta as f32).clamp(0., max);
        if next == 0. {
            self.scroll.resume(now);
            return;
        }
        let incoming = if self.combined {
            self.sources().map(|s| s.shown(&s.lines)).sum::<usize>()
        } else {
            self.shown(&self.lines)
        };
        if self.scroll.offset > 0.
            && next < self.limit as f32
            && len > self.limit
            && next < incoming as f32
        {
            // A reader who scrolls into the newer batch gets a fresh buffer.
            self.live();
        }
        self.pin(next);
    }
    pub(super) fn jump_to_parent(&mut self, seq: u64) -> bool {
        let rows = self.visible();
        let Some(reply) = rows.iter().find(|l| l.seq == seq) else {
            return false;
        };
        let Some(parent) = &reply.parent else {
            return false;
        };
        let Some(offset) = rows
            .iter()
            .rev()
            .position(|l| l.origin == reply.origin && l.id == parent.id && l.seq < seq)
        else {
            return false;
        };
        let target = rows[rows.len() - 1 - offset].seq;
        drop(rows);
        self.pin(offset as f32);
        self.scroll.target = Some(target);
        true
    }
    fn pin(&mut self, next: f32) {
        if self.scroll.offset == 0. {
            // Move the existing history instead of copying messages and their emotes.
            self.held = std::mem::take(&mut self.lines);
            if self.combined {
                for s in &mut self.linked {
                    s.held = std::mem::take(&mut s.lines)
                }
            }
        }
        self.glide = Glide::default();
        self.scroll = Scroll {
            offset: next,
            anchor: self
                .visible()
                .iter()
                .rev()
                .nth(next as usize)
                .map_or(0, |l| l.seq),
            ..Default::default()
        };
    }
    fn release_history(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let keep = self.limit.saturating_sub(self.lines.len());
        self.held.drain(..self.held.len().saturating_sub(keep));
        self.held.append(&mut self.lines);
        self.lines = std::mem::take(&mut self.held);
        if !self.reduced.is_empty() {
            self.refresh_spam();
        }
    }
    pub(super) fn live(&mut self) {
        self.scroll = Scroll::default();
        self.release_history();
        for s in &mut self.linked {
            s.release_history()
        }
    }
    pub(super) fn advance_scroll(&mut self, before: usize, now: Instant) {
        if self.scroll.offset == 0. {
            return;
        }
        let len = self.visible_len();
        if self.scroll.hold.is_some() {
            self.scroll.offset = if self.combined {
                self.sources()
                    .map(|s| s.shown(&s.lines))
                    .sum::<usize>()
                    .min(self.limit)
            } else {
                self.shown(&self.lines)
            } as f32;
        } else if self.scroll.paused() {
            // Moderation can remove rows on either side of the reading position.
            let newer = |source: &Room, rows: &VecDeque<Line>| {
                let start = rows.partition_point(|l| l.seq <= self.scroll.anchor);
                if source.reduced.is_empty() {
                    rows.len() - start
                } else {
                    rows.range(start..).filter(|l| !l.collapsed).count()
                }
            };
            let count = if self.combined {
                self.sources()
                    .map(|s| newer(s, &s.held))
                    .sum::<usize>()
                    .min(self.limit)
                    + self
                        .sources()
                        .map(|s| newer(s, &s.lines))
                        .sum::<usize>()
                        .min(self.limit)
            } else {
                newer(self, &self.held) + newer(self, &self.lines)
            };
            self.scroll.offset = count as f32;
        } else {
            self.scroll.offset += (len as f32) - (before as f32);
        }
        self.scroll.offset = self.scroll.offset.clamp(0., len.saturating_sub(1) as f32);
        self.scroll.advance(now);
        if self.scroll.offset == 0. {
            self.live()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_survives_busy_chat_and_returns_on_time() {
        let (tx, rx) = sync_channel(800);
        let mut room = Room::with_channels(Site::Twitch, "demo".into(), sync_channel(1).0, rx);
        let now = Instant::now();
        let logins = Default::default();
        let send = |i: usize| {
            tx.send(Event::Chat(Line::note(&format!("line {i}"))))
                .unwrap()
        };
        for i in 0..30 {
            send(i)
        }
        room.poll(true, true, &logins);
        room.scroll_by(3, now);
        for i in 30..730 {
            send(i)
        }
        for _ in 0..5 {
            room.poll(true, true, &logins);
        }
        assert!(room.scroll.paused());
        assert_eq!(
            room.visible()
                .iter()
                .rev()
                .nth(room.scroll.offset as usize)
                .unwrap()
                .text,
            "line 26"
        );
        assert_eq!(room.lines.len(), 350);
        room.scroll.resume(now);
        room.advance_scroll(room.visible_len(), now + Duration::from_millis(100));
        assert!(room.scroll.offset > 0. && room.scroll.offset < 353.);
        room.scroll_by(3, now);
        assert!(room.scroll.paused());
        room.scroll.resume(now);
        room.advance_scroll(room.visible_len(), now + Duration::from_secs(1));
        assert!(room.held.is_empty() && !room.scroll.moving());
        assert_eq!(room.lines.back().unwrap().text, "line 729");
    }
}
