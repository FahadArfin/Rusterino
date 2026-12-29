//! Short reading breaks use the same bounded history as manual scrollback.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, time::Duration};

#[derive(Default, Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(super) enum Mode {
    Off,
    Light,
    #[default]
    Balanced,
    Relaxed,
}
pub(super) const MODES: [Mode; 4] = [Mode::Off, Mode::Light, Mode::Balanced, Mode::Relaxed];

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub mode: Mode,
    pub(super) hover: bool,
}

impl Settings {
    pub fn load() -> Self {
        Self::from_path(&auth::dir().join("pausing.json"))
    }
    fn from_path(file: &std::path::Path) -> Self {
        fs::read(file)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }
    fn save(self, file: &std::path::Path) -> std::io::Result<()> {
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(&self)?)?;
        fs::rename(tmp, file)
    }
}

impl Mode {
    fn delay(self, rate: usize, repeat: bool) -> u64 {
        let tier = match rate {
            0..=5 if !repeat => return 0,
            0..=15 if repeat => 1,
            0..=15 => 0,
            16..=39 if !repeat => 1,
            16..=79 => 2,
            _ => 3,
        };
        match self {
            Self::Off => 0,
            Self::Light => [100, 400, 650, 1000][tier],
            Self::Balanced => [180, 800, 1200, 2000][tier],
            Self::Relaxed => [250, 1200, 1800, 2500][tier],
        }
    }
}

impl Room {
    // Measure only live input. History, local echoes and reconnect notices never start a pause.
    fn delay(&self, mode: Mode, now: Instant) -> u64 {
        if mode == Mode::Off {
            return 0;
        }
        let mut rate = 0;
        let mut counts = HashMap::<&str, u8>::new();
        let mut repeat = false;
        for s in self.sources().take(if self.combined { 3 } else { 1 }) {
            for line in s.lines.iter().rev().filter(|l| !l.collapsed) {
                let Some((at, _)) = line.live.as_ref() else {
                    continue;
                };
                if now.saturating_duration_since(*at) >= Duration::from_secs(1) {
                    break;
                }
                rate += 1;
                let text = line.text.trim();
                if !repeat && !text.is_empty() && rate < 40 {
                    let n = counts.entry(text).or_default();
                    *n += 1;
                    repeat = *n >= 5;
                }
                if rate >= 80 {
                    return mode.delay(rate, false);
                }
            }
        }
        mode.delay(rate, repeat)
    }
    pub(super) fn pace(&mut self, mode: Mode, hover: bool, now: Instant) -> bool {
        if self.scroll.automatic() {
            return self.scroll.release_if_due(now, hover);
        }
        if self.scroll.offset > 0. || self.scroll.moving() || (mode == Mode::Off && !hover) {
            return false;
        }
        let sources = if self.combined { 3 } else { 1 };
        let mut fresh = false;
        let mut waiting = 0;
        for s in self.sources().take(sources) {
            waiting += s.arrivals;
            fresh |= s
                .lines
                .iter()
                .rev()
                .filter(|l| !l.collapsed)
                .take(s.arrivals)
                .any(|l| l.live.is_some());
        }
        if waiting == 0 || (!hover && !fresh) || waiting >= self.visible_len() {
            return false;
        }
        let delay = self.delay(mode, now);
        if !hover && delay == 0 {
            return false;
        }
        // Pin what was on screen before this tick. Keep receiving and moderating
        // messages while the next batch fills, without cloning any chat bodies.
        self.pin_previous();
        if self.combined {
            for s in &mut self.linked {
                s.pin_previous()
            }
        }
        self.glide.pending = 0;
        self.scroll.hold(waiting, delay, hover, now);
        true
    }
    fn pin_previous(&mut self) {
        let split = if self.reduced.is_empty() {
            self.lines.len().saturating_sub(self.arrivals)
        } else {
            self.lines
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, l)| !l.collapsed)
                .take(self.arrivals)
                .last()
                .map_or(self.lines.len(), |(i, _)| i)
        };
        let incoming = self.lines.split_off(split);
        self.held = std::mem::replace(&mut self.lines, incoming);
    }
}

impl App {
    pub(super) unsafe fn pacing_menu(&mut self, x: i32, y: i32) {
        let mut items = Vec::new();
        for (mode, detail) in MODES.into_iter().zip([
            "Continuous scrolling",
            "Up to 1 second",
            "Up to 2 seconds",
            "Up to 2.5 seconds",
        ]) {
            let mark = if mode == self.pacing.mode { "✓ " } else { "" };
            items.push(format!("{mark}{mode:?}   •   {detail}"));
        }
        items.push(format!(
            "{}Pause on hover",
            if self.pacing.hover { "✓ " } else { "" }
        ));
        match self.menu(&items, x, y) {
            n @ 1..=4 => self.pacing.mode = MODES[n - 1],
            5 => self.pacing.hover = !self.pacing.hover,
            _ => return,
        }
        self.apply_pacing();
    }
    pub(super) unsafe fn apply_pacing(&mut self) -> bool {
        self.hover_since = None;
        if let Some(room) = self.rooms.get_mut(self.active)
            && room.scroll.automatic()
        {
            room.scroll.resume(Instant::now());
        }
        if !self.testing && self.pacing.save(&auth::dir().join("pausing.json")).is_err() {
            self.say("Chat pausing changed for this session only");
            return false;
        }
        self.update();
        true
    }
    pub(super) fn hover_pause(&mut self, now: Instant) -> bool {
        if self.pacing.hover
            && let Some((x, y)) = self.pointer
            && self.selection.hit(x, y).is_some()
        {
            return now.saturating_duration_since(*self.hover_since.get_or_insert(now))
                >= Duration::from_millis(250);
        }
        self.hover_since = None;
        false
    }
}

// Run in the updater's hidden window with synthetic messages and no network.
pub(super) unsafe fn check(a: &mut App, w: i32, h: i32) {
    let (tx, rx) = sync_channel(64);
    let mut r = Room::with_channels(Site::Twitch, "demo".into(), sync_channel(1).0, rx);
    r.status = "Connected".into();
    let now = Instant::now();
    for i in 0..24 {
        tx.send(Event::Chat(Line {
            name: format!("viewer{i}"),
            text: format!("Earlier message {i}"),
            ..Default::default()
        }))
        .unwrap();
    }
    r.tick(false);
    let last = r.lines.back().unwrap().seq;
    a.rooms.push(r);
    a.select(a.rooms.len() - 1);
    for i in 0..40 {
        tx.send(Event::Chat(Line {
            name: format!("viewer{i}"),
            text: format!("New message {i}"),
            live: Some((now, i.to_string())),
            ..Default::default()
        }))
        .unwrap();
    }
    let r = &mut a.rooms[a.active];
    r.poll(true, true, &a.logins);
    r.pace(a.pacing.mode, false, now);
    let dc = GetDC(a.hw);
    a.paint(dc, w, h);
    assert!(a.rooms[a.active].scroll.automatic());
    assert!(a.selection.spans.iter().any(|s| s.point.0 == last));
    assert!(a.selection.spans.iter().all(|s| s.point.0 <= last));
    a.pacing.hover = true;
    a.pointer = Some((100, h - 90));
    assert!(!a.hover_pause(now));
    assert!(a.hover_pause(now + Duration::from_millis(300)));
    a.pointer = None;
    assert!(!a.hover_pause(now + Duration::from_millis(310)));
    assert!(a.key(35));
    let r = &mut a.rooms[a.active];
    assert!(r.scroll.moving());
    r.advance_scroll(r.visible_len(), Instant::now() + Duration::from_secs(1));
    a.paint(dc, w, h);
    assert!(a.selection.spans.iter().any(|s| s.point.0 > last));
    a.step_reply(true);
    let newest = a.rooms[a.active].reply.as_ref().unwrap().seq;
    a.step_reply(true);
    assert!(a.rooms[a.active].reply.as_ref().unwrap().seq < newest);
    a.step_reply(false);
    assert_eq!(a.rooms[a.active].reply.as_ref().unwrap().seq, newest);
    a.step_reply(false);
    assert!(a.rooms[a.active].reply.is_none());
    ReleaseDC(a.hw, dc);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(site: Site) -> (Room, SyncSender<Event>) {
        let (tx, rx) = sync_channel(500);
        let mut r = Room::with_channels(site, "fixture".into(), sync_channel(1).0, rx);
        r.status = "Connected".into();
        for _ in 0..10 {
            tx.send(Event::Chat(Line::note("history"))).unwrap()
        }
        r.tick(false);
        (r, tx)
    }
    fn burst(tx: &SyncSender<Event>, n: usize, t: Instant, same: bool) {
        for i in 0..n {
            tx.send(Event::Chat(Line {
                live: Some((t, i.to_string())),
                text: if same {
                    "Kappa".into()
                } else {
                    format!("line {i}")
                },
                ..Default::default()
            }))
            .unwrap()
        }
    }

    #[test]
    fn modes_persist_and_bound_the_pause() {
        let path = std::env::temp_dir().join(format!("rusterino-pace-{}.json", std::process::id()));
        assert_eq!(Settings::default().mode, Mode::Balanced);
        assert!(!Settings::default().hover);
        for (mode, expected) in MODES.into_iter().zip([
            [0, 0, 0, 0, 0],
            [0, 100, 400, 650, 1000],
            [0, 180, 800, 1200, 2000],
            [0, 250, 1200, 1800, 2500],
        ]) {
            Settings { mode, hover: true }.save(&path).unwrap();
            let saved = Settings::from_path(&path);
            assert_eq!(saved.mode, mode);
            assert!(saved.hover);
            assert_eq!(
                [5, 6, 16, 40, 80].map(|rate| saved.mode.delay(rate, false)),
                expected
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn traffic_holds_then_catches_up_without_extending_the_deadline() {
        let (mut r, tx) = room(Site::Twitch);
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        let logins = Default::default();
        assert!(!r.pace(Mode::Balanced, false, now));
        burst(&tx, 40, now, false);
        r.poll(true, true, &logins);
        assert!(!r.pace(Mode::Off, false, now));
        assert!(r.pace(Mode::Balanced, false, now));
        assert_eq!(r.scroll.progress(after(600)), Some(0.5));
        assert!(!r.scroll.paused());
        burst(&tx, 30, now, false);
        r.poll(true, true, &logins);
        assert_eq!(r.scroll.offset, 70.);
        assert_eq!(r.visible().iter().rev().nth(70).unwrap().text, "history");
        r.pace(Mode::Balanced, false, after(1199));
        assert!(!r.scroll.moving());
        r.pace(Mode::Balanced, false, after(1200));
        assert!(r.scroll.moving());
        r.advance_scroll(r.visible_len(), after(1350));
        assert!((r.scroll.offset - 17.5).abs() < 0.1);
        r.advance_scroll(r.visible_len(), after(1500));
        assert!(!r.scroll.automatic() && r.held.is_empty());
        assert_eq!(r.lines.len(), 80);
        assert_eq!(r.delay(Mode::Balanced, after(1500)), 0);
    }

    #[test]
    fn spam_and_hover_yield_to_manual_scrolling() {
        let (mut r, tx) = room(Site::Twitch);
        let now = Instant::now();
        burst(&tx, 5, now, true);
        r.poll(true, true, &Default::default());
        assert!(r.pace(Mode::Balanced, false, now));
        assert_eq!(r.trend(now), Some("Kappa"));
        r.pace(Mode::Balanced, true, now + Duration::from_secs(5));
        assert!(!r.scroll.moving());
        r.pace(Mode::Balanced, false, now + Duration::from_secs(6));
        assert!(r.scroll.moving());
        r.scroll_by(3, now);
        assert!(r.scroll.paused());
        assert!(!r.pace(Mode::Balanced, true, now + Duration::from_secs(8)));
        assert!(r.scroll.paused());
        r.live();
        burst(&tx, 1, now, false);
        r.poll(true, true, &Default::default());
        assert!(r.pace(Mode::Off, true, now));
        assert_eq!(r.scroll.progress(now), Some(1.));
        r.pace(Mode::Off, false, now);
        assert!(r.scroll.moving());
    }

    #[test]
    fn combined_chat_uses_only_visible_sources() {
        let (mut r, tx) = room(Site::Twitch);
        let (other, kick) = room(Site::Kick);
        r.linked.push(other);
        let t = Instant::now();
        burst(&tx, 4, t, false);
        burst(&kick, 12, t, false);
        r.poll(true, true, &Default::default());
        assert!(!r.pace(Mode::Balanced, false, t));
        r.combined = true;
        assert!(r.pace(Mode::Balanced, false, t));
        assert_eq!(r.scroll.offset, 16.);
        assert_eq!(r.scroll.progress(t), Some(1.));
        r.choose(Site::Kick);
        assert!(!r.scroll.automatic());
        assert_eq!(r.lines.len(), 22);
        assert_eq!(r.linked[0].lines.len(), 14);
    }
}
