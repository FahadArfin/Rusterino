use super::*;
use crate::emote_disk::Store;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

pub(super) const IMAGE_READY: u32 = WM_APP + 7;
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
    pub(super) chat_retry: Option<String>,
    active: HashSet<String>,
    failed: HashMap<String, (Instant, u64)>,
    jobs: SyncSender<String>,
    results: Receiver<Response>,
    disk: Option<Arc<OnceLock<Store>>>,
}

impl Cache {
    pub(super) fn new(hwnd: HWND, testing: bool) -> Self {
        let root = (!testing).then(|| auth::dir().join("emote-cache"));
        Self::workers(hwnd as usize, root)
    }
    fn workers(hwnd: usize, root: Option<PathBuf>) -> Self {
        let disk = root.as_ref().map(|_| Arc::new(OnceLock::new()));
        let (jobs, inbox) = sync_channel::<String>(WORKERS);
        let (done, results) = sync_channel(WORKERS);
        let inbox = Arc::new(Mutex::new(inbox));
        for _ in 0..WORKERS {
            let inbox = Arc::clone(&inbox);
            let done = done.clone();
            let disk = disk.clone();
            let root = root.clone();
            thread::spawn(move || {
                let store = disk
                    .as_ref()
                    .zip(root)
                    .map(|(slot, path)| slot.get_or_init(|| Store::open(path)));
                loop {
                    // Release the receiver lock before doing network or decode work.
                    let request = inbox.lock().unwrap().recv();
                    let Ok(url) = request else { break };
                    let bitmap = emotes::fetch_cached(&url, store);
                    if done.send((url, bitmap)).is_err() {
                        break;
                    }
                    if hwnd != 0 {
                        unsafe {
                            PostMessageW(hwnd as HWND, IMAGE_READY, 0, 0);
                        }
                    }
                }
            });
        }
        let mut cache = Self::with_channels(jobs, results);
        cache.disk = disk;
        cache
    }

    fn with_channels(jobs: SyncSender<String>, results: Receiver<Response>) -> Self {
        Self {
            map: HashMap::new(),
            last_seen: HashMap::new(),
            frame: 0,
            pending: Vec::new(),
            chat_retry: None,
            active: HashSet::new(),
            failed: HashMap::new(),
            jobs,
            results,
            disk: None,
        }
    }

    pub(super) fn fixture_image(&mut self, url: &str) {
        let width = if url == "fixture:LOL" { 36 } else { 12 };
        let frame = image::Frame::new(image::RgbaImage::from_pixel(
            width,
            12,
            image::Rgba([255, 128, 0, 255]),
        ));
        let next = image::Frame::new(image::RgbaImage::from_pixel(
            width,
            12,
            image::Rgba([0, 128, 255, 255]),
        ));
        let bitmap = Bitmap::decode(image::Frames::new(Box::new(
            [Ok(frame), Ok(next)].into_iter(),
        )))
        .unwrap();
        self.map.insert(url.into(), Some(bitmap));
        self.last_seen.insert(url.into(), self.frame);
    }

    pub(super) fn begin_frame(&mut self) {
        // Painting reissues the visible requests. A search or scroll never
        // leaves hundreds of obsolete thumbnails ahead of the new results.
        // Keep a filtered frame only while the emote is in use.
        for (url, last) in &self.last_seen {
            if last.wrapping_add(1) == self.frame
                && let Some(Some(b)) = self.map.get_mut(url)
            {
                b.clear_scaled();
            }
        }
        self.frame = self.frame.wrapping_add(1);
        self.pending.clear();
        self.chat_retry = None;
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
        if self.release_frames(url, false) > 0 {
            self.map.remove(url);
            self.last_seen.remove(url);
        }
    }
    fn release_frames(&mut self, url: &str, offscreen_only: bool) -> usize {
        let mut released = 0;
        while released < 400_000 {
            let Some(old) = self
                .last_seen
                .iter()
                .filter(|(key, last)| {
                    (!offscreen_only || **last != self.frame)
                        && key.as_str() != url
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
        released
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
        self.dispatch();
        dirty
    }

    pub(super) fn dispatch(&mut self) {
        // Reclaim stale loops only after the full visible set has been painted.
        // Keep the still frame displayed until the replacement has arrived.
        if self.active.is_empty()
            && self.pending.is_empty()
            && let Some(url) = self.chat_retry.take()
            && !self.failed.contains_key(&url)
            && self
                .map
                .get(&url)
                .is_some_and(|v| v.as_ref().is_some_and(|b| b.deferred && !b.animated()))
            && self.release_frames(&url, true) > 0
            && self.jobs.try_send(url.clone()).is_ok()
        {
            self.active.insert(url);
        }
        while self.active.len() < WORKERS && !self.pending.is_empty() && self.reserve() {
            // Let local tiles fill the grid before slow network requests.
            let hit = self
                .disk
                .as_ref()
                .and_then(|slot| slot.get())
                .and_then(|store| self.pending.iter().rposition(|url| store.cached(url)));
            let url = match hit {
                Some(i) => self.pending.remove(i),
                None => self.pending.pop().unwrap(),
            };
            if self.jobs.try_send(url.clone()).is_err() {
                self.pending.push(url);
                break;
            }
            self.active.insert(url);
        }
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
    fn visible_chat_reclaims_offscreen_animation_only() {
        let (mut cache, inbox, _done) = fixture();
        let animated = || {
            Bitmap::decode(image::Frames::new(Box::new(
                (0..2).map(|_| Ok(image::Frame::new(image::RgbaImage::new(8, 8)))),
            )))
            .unwrap()
        };
        for key in ["old", "visible", "deferred"] {
            let mut b = animated();
            if key == "deferred" {
                b.discard_animation();
            }
            cache.map.insert(key.into(), Some(b));
            cache.last_seen.insert(key.into(), 0);
        }
        cache.begin_frame();
        cache.get("visible");
        cache.get("deferred");
        cache.chat_retry = Some("deferred".into());
        cache.tick();
        assert_eq!(inbox.try_recv().unwrap(), "deferred");
        assert!(cache.get("visible").unwrap().animated());
        assert!(!cache.get("old").unwrap().animated());
        assert!(cache.get("deferred").is_some());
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
