use super::*;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

const WORKERS: usize = 3;
const CAPACITY: usize = 192;
const RETRY: Duration = Duration::from_secs(60);

type Images = HashMap<String, Option<Bitmap>>;
type Response = (String, Option<Bitmap>);

pub(super) struct Cache {
    pub(super) map: Images,
    last_seen: HashMap<String, u64>,
    frame: u64,
    pending: Vec<String>,
    active: HashSet<String>,
    failed: HashMap<String, (Instant, u64)>,
    jobs: SyncSender<String>,
    results: Receiver<Response>,
}

impl Cache {
    pub(super) fn new() -> Self {
        let (jobs, inbox) = sync_channel::<String>(WORKERS);
        let (done, results) = sync_channel(WORKERS);
        let inbox = Arc::new(Mutex::new(inbox));
        for _ in 0..WORKERS {
            let inbox = Arc::clone(&inbox);
            let done = done.clone();
            thread::spawn(move || {
                loop {
                    // Release the receiver lock before doing network or decode work.
                    let request = inbox.lock().unwrap().recv();
                    let Ok(url) = request else { break };
                    let bitmap = emotes::fetch(&url);
                    if done.send((url, bitmap)).is_err() {
                        break;
                    }
                }
            });
        }
        Self::with_channels(jobs, results)
    }

    fn with_channels(jobs: SyncSender<String>, results: Receiver<Response>) -> Self {
        Self {
            map: HashMap::new(),
            last_seen: HashMap::new(),
            frame: 0,
            pending: Vec::new(),
            active: HashSet::new(),
            failed: HashMap::new(),
            jobs,
            results,
        }
    }

    pub(super) fn begin_frame(&mut self) {
        // Painting reissues the visible requests. A search or scroll never
        // leaves hundreds of obsolete thumbnails ahead of the new results.
        self.frame = self.frame.wrapping_add(1);
        self.pending.clear();
    }

    pub(super) fn get(&mut self, url: &str) -> Option<&Bitmap> {
        if let Some(frame) = self.last_seen.get_mut(url) {
            *frame = self.frame;
            return self.map.get(url)?.as_ref();
        }
        if let Some((_, frame)) = self.failed.get_mut(url) {
            *frame = self.frame;
            return None;
        }
        if !self.active.contains(url) {
            // The picker and its hover preview paint after the chat.
            // Move repeat requests to the top without duplicating a job.
            if let Some(i) = self.pending.iter().position(|s| s == url) {
                let job = self.pending.remove(i);
                self.pending.push(job);
            } else {
                if self.pending.len() == CAPACITY {
                    self.pending.remove(0);
                }
                self.pending.push(url.into());
            }
        }
        None
    }

    // Give a hovered animation priority over the least recently seen frames.
    pub(super) fn promote(&mut self, url: &str) {
        if !self
            .map
            .get(url)
            .is_some_and(|v| v.as_ref().is_some_and(|b| b.deferred))
        {
            return;
        }
        let mut released = 0;
        while released < 400_000 {
            let Some(old) = self
                .last_seen
                .iter()
                .filter(|(key, _)| {
                    key.as_str() != url
                        && self
                            .map
                            .get(*key)
                            .is_some_and(|v| v.as_ref().is_some_and(Bitmap::animated))
                })
                .min_by_key(|(_, when)| **when)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(Some(b)) = self.map.get_mut(&old) {
                released += b.discard_animation();
            }
        }
        if released > 0 {
            self.map.remove(url);
            self.last_seen.remove(url);
        }
    }
    fn reserve(&mut self) -> bool {
        // Count the worker slots too, including completed but unread images.
        if self.map.len() + self.active.len() < CAPACITY {
            return true;
        }
        let Some((key, _)) = self
            .last_seen
            .iter()
            .filter(|(_, frame)| **frame != self.frame)
            .min_by_key(|(_, frame)| **frame)
        else {
            return false;
        };
        self.map.remove(key);
        let key = key.clone();
        self.last_seen.remove(&key);
        true
    }

    pub(super) fn tick(&mut self) -> bool {
        let mut dirty = false;
        let now = Instant::now();
        self.failed.retain(|_, (until, frame)| {
            dirty |= *until <= now && *frame == self.frame;
            *until > now
        });
        for (url, image) in self.results.try_iter() {
            self.active.remove(&url);
            if image.is_some() {
                self.last_seen.insert(url.clone(), self.frame);
                self.map.insert(url, image);
                dirty = true;
            } else {
                if self.failed.len() >= CAPACITY {
                    if let Some((oldest, _)) =
                        self.failed.iter().min_by_key(|(_, (until, _))| *until)
                    {
                        let oldest = oldest.clone();
                        self.failed.remove(&oldest);
                    }
                }
                self.failed.insert(url, (now + RETRY, self.frame));
            }
        }
        while self.active.len() < WORKERS && !self.pending.is_empty() && self.reserve() {
            let url = self.pending.pop().unwrap();
            if self.jobs.try_send(url.clone()).is_err() {
                self.pending.push(url);
                break;
            }
            self.active.insert(url);
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Cache, Receiver<String>, SyncSender<Response>) {
        let (jobs, inbox) = sync_channel(WORKERS);
        let (done, results) = sync_channel(WORKERS);
        (Cache::with_channels(jobs, results), inbox, done)
    }

    #[test]
    fn newly_visible_only_and_hover_first() {
        let (mut cache, inbox, _done) = fixture();
        cache.get("old");
        cache.begin_frame();
        for url in ["chat", "preview", "tile", "preview"] {
            cache.get(url);
        }
        cache.tick();
        assert_eq!(
            inbox.try_iter().collect::<Vec<_>>(),
            ["preview", "tile", "chat"]
        );
        cache.begin_frame();
        cache.get("preview");
        assert!(cache.pending.is_empty());
    }

    #[test]
    fn failed_requests_back_off_and_can_retry() {
        let (mut cache, inbox, done) = fixture();
        cache.get("broken");
        cache.tick();
        let url = inbox.try_recv().unwrap();
        assert!(done.send((url, None)).is_ok());
        assert!(!cache.tick());
        cache.begin_frame();
        cache.get("broken");
        assert!(cache.pending.is_empty());
        cache.failed.get_mut("broken").unwrap().0 = Instant::now();
        assert!(cache.tick());
        cache.get("broken");
        cache.tick();
        assert_eq!(inbox.try_recv().unwrap(), "broken");
    }

    #[test]
    fn retain_visible_and_reserve_worker_capacity() {
        let (mut cache, inbox, _done) = fixture();
        for i in 0..CAPACITY {
            cache.map.insert(i.to_string(), None);
            cache.last_seen.insert(i.to_string(), 0);
        }
        cache.get("blocked");
        cache.tick();
        assert!(inbox.try_recv().is_err());
        cache.begin_frame();
        cache.get("0");
        for i in 0..CAPACITY * 2 {
            cache.get(&format!("tile{i}"));
        }
        assert_eq!(cache.pending.len(), CAPACITY);
        cache.tick();
        assert!(cache.map.contains_key("0"));
        assert_eq!(cache.map.len() + cache.active.len(), CAPACITY);
        assert_eq!(inbox.try_iter().count(), WORKERS);
    }
}
