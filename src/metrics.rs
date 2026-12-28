//! Per-room live audience information. Chatters are people seen speaking on
//! this client, not an estimate derived from the platform's viewer count.
use crate::chat::{HTTP, Line, Login, Site, get};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    hash::{BuildHasher, RandomState},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(300);
const MAX_USERS: usize = 32_768;
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub struct Metrics {
    pub viewers: Option<u64>,
    pub chatters: usize,
    pub chatters_capped: bool,
    hash: RandomState,
    last_seen: HashMap<u64, Instant>,
    last_seq: u64,
    next_trim: Option<Instant>,
    overflow: Option<Instant>,
    pending: Option<Receiver<Option<u64>>>,
    next_poll: Option<Instant>,
}

impl Metrics {
    pub fn tick(
        &mut self,
        site: Site,
        channel: &str,
        login: &Login,
        lines: &VecDeque<Line>,
    ) -> bool {
        let now = Instant::now();
        let mut dirty = self.observe(lines, now);
        if let Some(rx) = &self.pending {
            let count = match rx.try_recv() {
                Err(TryRecvError::Empty) => return dirty,
                Err(TryRecvError::Disconnected) => None,
                Ok(count) => count,
            };
            dirty |= self.viewers != count;
            self.viewers = count;
            self.pending = None;
        }
        if self.next_poll.is_none_or(|t| now >= t) {
            // Bound the total work even when many rooms open or reconnect at once.
            self.next_poll = Some(now + Duration::from_secs(2));
            if let Some(permit) = Permit::take() {
                let (tx, rx) = sync_channel(1);
                let channel = channel.to_owned();
                let (token, client) = (login.token.clone(), login.client.clone());
                let spawned = thread::Builder::new().spawn(move || {
                    let _permit = permit;
                    let _ = tx.send(viewer_count(site, &channel, &token, &client));
                });
                if spawned.is_ok() {
                    self.next_poll = Some(now + Duration::from_secs(60));
                    self.pending = Some(rx);
                }
            }
        }
        dirty
    }

    fn observe(&mut self, lines: &VecDeque<Line>, now: Instant) -> bool {
        if self.next_trim.is_none_or(|t| now >= t) {
            self.next_trim = Some(now + Duration::from_secs(1));
            self.last_seen
                .retain(|_, at| now.saturating_duration_since(*at) < WINDOW);
            if self
                .overflow
                .is_some_and(|at| now.saturating_duration_since(at) >= WINDOW)
            {
                self.overflow = None;
            }
        }
        // Room sequence numbers increase independently of scrollback eviction.
        // Only scan the new tail. Hashing avoids retaining raw account IDs.
        let previous = self.last_seq;
        for line in lines.iter().rev().take_while(|line| line.seq > previous) {
            self.last_seq = self.last_seq.max(line.seq);
            let Some((at, user)) = &line.live else {
                continue;
            };
            if user.is_empty() || now.saturating_duration_since(*at) >= WINDOW {
                continue;
            }
            let id = self.hash.hash_one(user);
            if let Some(last) = self.last_seen.get_mut(&id) {
                *last = (*last).max(*at);
            } else if self.last_seen.len() < MAX_USERS {
                self.last_seen.insert(id, *at);
            } else {
                self.overflow = Some(now);
            }
        }
        let old = (self.chatters, self.chatters_capped);
        self.chatters = self.last_seen.len();
        self.chatters_capped = self.overflow.is_some();
        old != (self.chatters, self.chatters_capped)
    }
}

struct Permit;
impl Permit {
    fn take() -> Option<Self> {
        IN_FLIGHT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 3).then_some(n + 1)
            })
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    }
}

fn viewer_count(site: Site, channel: &str, token: &str, client: &str) -> Option<u64> {
    if site.parse(channel).as_deref() != Some(channel) {
        return None;
    }
    match site {
        Site::Twitch if token.is_empty() => {
            // DecAPI only receives the public channel name. Offline and error
            // messages are deliberately not interpreted as audience numbers.
            let mut response = HTTP
                .get(format!("https://decapi.me/twitch/viewercount/{channel}"))
                .call()
                .ok()?;
            response
                .body_mut()
                .with_config()
                .limit(128)
                .read_to_string()
                .ok()?
                .trim()
                .parse()
                .ok()
        }
        Site::Twitch => {
            let data: Value = HTTP
                .get("https://api.twitch.tv/helix/streams")
                .query("user_login", channel)
                .header("Authorization", format!("Bearer {token}"))
                .header("Client-Id", client)
                .call()
                .ok()?
                .body_mut()
                .read_json()
                .ok()?;
            data["data"][0]["viewer_count"].as_u64()
        }
        Site::Kick => get(&format!(
            "https://kick.com/api/v2/channels/{channel}/livestream"
        ))
        .ok()?["data"]["viewers"]
            .as_u64(),
        Site::YouTube => {
            let req = HTTP
                .get("https://youtube.googleapis.com/youtube/v3/videos")
                .query("id", channel)
                .query("part", "liveStreamingDetails")
                .query("fields", "items(liveStreamingDetails(concurrentViewers))");
            let req = if token.is_empty() {
                let key = crate::auth::setting("YOUTUBE_API_KEY");
                if key.is_empty() {
                    return None;
                }
                req.header("X-Goog-Api-Key", key)
            } else {
                req.header("Authorization", format!("Bearer {token}"))
            };
            let data: Value = req.call().ok()?.body_mut().read_json().ok()?;
            data["items"][0]["liveStreamingDetails"]["concurrentViewers"]
                .as_str()?
                .parse()
                .ok()
        }
    }
}

pub fn compact(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    let (divisor, unit) = if n >= 999_500_000 {
        (1_000_000_000, "b")
    } else if n >= 999_500 {
        (1_000_000, "m")
    } else {
        (1_000, "k")
    };
    if n as u128 >= 100 * divisor {
        return format!("{}{unit}", (n as u128 + divisor / 2) / divisor);
    }
    let tenths = (n as u128 * 10 + divisor / 2) / divisor;
    if tenths % 10 == 0 {
        format!("{}{unit}", tenths / 10)
    } else {
        format!("{}.{}{unit}", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(seq: u64, at: Instant, user: &str) -> Line {
        Line {
            seq,
            live: Some((at, user.to_string())),
            ..Default::default()
        }
    }
    #[test]
    fn counts_observed_chatters_independently_of_scrollback() {
        let start = Instant::now();
        let mut metrics = Metrics::default();
        let later = start + Duration::from_secs(10);
        let lines = VecDeque::from([
            line(1, start, "a"),
            line(2, start, "b"),
            line(3, later, "a"),
            line(4, later, ""),
            Line {
                seq: 5,
                ..Default::default()
            },
        ]);
        assert!(metrics.observe(&lines, later));
        assert_eq!(metrics.chatters, 2);
        assert!(!metrics.observe(&lines, later));
        assert!(metrics.observe(&VecDeque::new(), start + WINDOW));
        assert_eq!(metrics.chatters, 1);
        assert!(metrics.observe(&lines, later + WINDOW));
        assert_eq!(metrics.chatters, 0);
    }
    #[test]
    fn compact_counts() {
        for (n, expected) in [
            (0, "0"),
            (999, "999"),
            (1000, "1k"),
            (1234, "1.2k"),
            (20_000, "20k"),
            (123_888, "124k"),
            (999_500, "1m"),
            (999_999, "1m"),
            (12_345_678, "12.3m"),
        ] {
            assert_eq!(compact(n), expected);
        }
    }
    #[test]
    #[ignore = "Requires internet access and an active stream"]
    fn live_guest_counts() {
        for site in [Site::Twitch, Site::Kick] {
            let count = viewer_count(site, "xqc", "", "");
            println!("{site:?} {count:?}");
            assert!(count.is_some());
        }
    }
}
