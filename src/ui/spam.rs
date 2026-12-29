//! Per-source, local filtering. Keep the original lines in the moderated
//! buffers so turning the filter off never resurrects a deleted message.
use super::*;
use std::time::Duration;

#[derive(PartialEq)]
pub(super) enum Sender {
    Id(String),
    Login(String),
}
fn handle(line: &Line) -> &str {
    if line.sender_login.is_empty() {
        &line.name
    } else {
        &line.sender_login
    }
}
impl Sender {
    fn matches(&self, line: &Line) -> bool {
        match self {
            Self::Id(id) => line.author_id() == id,
            Self::Login(name) => {
                line.author_id().is_empty() && handle(line).eq_ignore_ascii_case(name)
            }
        }
    }
}
pub(super) struct Action {
    site: Site,
    sender: Sender,
    name: String,
    reduced: bool,
}
impl Action {
    pub(super) fn label(&self) -> String {
        let action = if self.reduced {
            "Show repeats"
        } else {
            "Reduce spam"
        };
        format!(
            "{action} from @{}",
            self.name.trim_start_matches('@').replace('&', "&&")
        )
    }
}
impl Room {
    pub(super) fn shown(&self, lines: &VecDeque<Line>) -> usize {
        if self.reduced.is_empty() {
            lines.len()
        } else {
            lines.iter().filter(|l| !l.collapsed).count()
        }
    }
    pub(super) fn spam_action(&self, seq: u64) -> Option<Action> {
        let line = self.visible().into_iter().find(|l| l.seq == seq)?;
        if line.name.is_empty() || line.local_echo {
            return None;
        }
        let site = line.origin.unwrap_or(self.site);
        let source = self.source(site)?;
        let sender = if !line.author_id().is_empty() {
            Sender::Id(line.author_id().into())
        } else if site != Site::YouTube {
            Sender::Login(handle(line).into())
        } else {
            return None;
        };
        Some(Action {
            site,
            sender,
            name: line.name.clone(),
            reduced: source.reduced.iter().any(|s| s.matches(line)),
        })
    }
    pub(super) fn toggle_spam(&mut self, action: Action) {
        let before = self.visible_len();
        let source = if self.site == action.site {
            &mut *self
        } else if let Some(r) = self.linked.iter_mut().find(|s| s.site == action.site) {
            r
        } else {
            return;
        };
        if action.reduced {
            source.reduced.retain(|s| s != &action.sender);
        } else {
            source.reduced.push(action.sender);
        }
        source.refresh_spam();
        self.glide = Glide::default();
        self.advance_scroll(before, Instant::now());
    }
    pub(super) fn refresh_spam(&mut self) {
        // Borrow message text for one pass, without copying chat history.
        let mut recent = HashMap::new();
        for line in self.held.iter_mut().chain(&mut self.lines) {
            line.collapsed = false;
            if line.local_echo || line.name.is_empty() {
                continue;
            }
            let Some(sender) = self.reduced.iter().position(|s| s.matches(line)) else {
                continue;
            };
            let now = line.live.as_ref().map(|(t, _)| *t);
            if let Some(previous) = recent.insert((sender, line.text.trim()), now) {
                line.collapsed = match (previous, now) {
                    (Some(a), Some(b)) => b.saturating_duration_since(a) < Duration::from_secs(30),
                    (None, None) => true,
                    _ => false,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn room(site: Site) -> (Room, SyncSender<Event>) {
        let (tx, rx) = sync_channel(32);
        (
            Room::with_channels(site, "demo".into(), sync_channel(1).0, rx),
            tx,
        )
    }
    fn chat(id: &str, who: &str, text: &str, when: Instant) -> Event {
        Event::Chat(Line {
            id: id.into(),
            name: who.into(),
            text: text.into(),
            live: Some((when, who.into())),
            ..Default::default()
        })
    }
    fn ids(r: &Room) -> Vec<&str> {
        r.visible().into_iter().map(|l| l.id.as_str()).collect()
    }
    #[test]
    fn repeated_bursts_are_reversible_and_scoped_to_the_selected_account() {
        let (mut r, tx) = room(Site::Twitch);
        let t = Instant::now();
        for (id, user, text) in [
            ("1", "Alice", "Kappa hello"),
            ("2", "Alice", "Kappa hello"),
            ("3", "Bob", "Kappa hello"),
            ("4", "Alice", "different"),
            ("5", "Alice", "Kappa hello"),
        ] {
            tx.send(chat(id, user, text, t)).unwrap();
        }
        r.tick(false);
        let action = r.spam_action(r.lines[1].seq).unwrap();
        assert_eq!(action.label(), "Reduce spam from @Alice");
        r.toggle_spam(action);
        assert_eq!(ids(&r), ["1", "3", "4"]);
        tx.send(chat(
            "6",
            "Alice",
            "Kappa hello",
            t + Duration::from_secs(20),
        ))
        .unwrap();
        r.tick(true);
        assert_eq!(r.arrivals, 0);
        assert_eq!(r.glide.pending, 0);
        tx.send(chat(
            "7",
            "Alice",
            "Kappa hello",
            t + Duration::from_secs(50),
        ))
        .unwrap();
        r.tick(true);
        assert_eq!(ids(&r), ["1", "3", "4", "7"]);
        tx.send(Event::Remove("1".into())).unwrap();
        r.tick(false);
        assert_eq!(ids(&r), ["2", "3", "4", "7"]);
        let undo = r.spam_action(r.lines[0].seq).unwrap();
        assert_eq!(undo.label(), "Show repeats from @Alice");
        r.toggle_spam(undo);
        assert_eq!(ids(&r), ["2", "3", "4", "5", "6", "7"]);
    }
    #[test]
    fn combined_pause_keeps_one_copy_and_respects_moderation() {
        let (mut r, tx) = room(Site::Twitch);
        let (mut s, other) = room(Site::Kick);
        let t = Instant::now();
        tx.send(chat("1", "Alice", "repeat", t)).unwrap();
        r.tick(false);
        for id in ["2", "3", "4"] {
            other.send(chat(id, "Alice", "repeat", t)).unwrap();
        }
        s.tick(false);
        let seq = s.lines[1].seq;
        r.linked.push(s);
        r.combined = true;
        r.toggle_spam(r.spam_action(seq).unwrap());
        assert_eq!(ids(&r), ["1", "2"]);
        r.scroll_by(1, t);
        other.send(chat("5", "Alice", "repeat", t)).unwrap();
        r.linked[0].tick(false);
        r.advance_scroll(2, t);
        assert_eq!(r.visible_len(), 2);
        assert_eq!(r.scroll.offset, 1.);
        assert_eq!(ids(&r), ["1", "2"]);
        other
            .send(Event::Clear {
                login: "Alice".into(),
                user_id: "Alice".into(),
            })
            .unwrap();
        r.linked[0].tick(false);
        r.advance_scroll(2, t);
        assert_eq!(ids(&r), ["1"]);
        assert_eq!(r.scroll.offset, 0.);
    }
    #[test]
    fn rollover_keeps_one_visible_copy() {
        let (mut r, tx) = room(Site::Twitch);
        r.limit = 2;
        let t = Instant::now();
        tx.send(chat("1", "Alice", "repeat", t)).unwrap();
        r.tick(false);
        r.toggle_spam(r.spam_action(r.lines[0].seq).unwrap());
        for id in ["2", "3", "4"] {
            tx.send(chat(id, "Alice", "repeat", t)).unwrap();
        }
        r.tick(false);
        assert_eq!(ids(&r), ["3"]);
    }
}
