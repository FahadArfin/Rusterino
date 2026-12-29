//! Best-effort cache of public, compressed emote files. Only workers touch disk.
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime},
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 2048;
const TTL: Duration = Duration::from_secs(30 * 86400);
pub const MAX_FILE: u64 = 1_000_000;

fn key(url: &str) -> Option<String> {
    const PROVIDERS: [&str; 5] = [
        "https://static-cdn.jtvnw.net/emoticons/v2/",
        "https://cdn.7tv.app/emote/",
        "https://cdn.betterttv.net/emote/",
        "https://cdn.betterttv.net/frankerfacez_emote/",
        "https://files.kick.com/emotes/",
    ];
    PROVIDERS
        .iter()
        .any(|prefix| url.starts_with(prefix))
        .then(|| format!("{:x}", Sha256::digest(url.as_bytes())))
}

struct Entry {
    bytes: u64,
    used: SystemTime,
}
#[derive(Default)]
struct Index {
    files: HashMap<String, Entry>,
    bytes: u64,
}
impl Index {
    fn forget(&mut self, key: &str) {
        if let Some(old) = self.files.remove(key) {
            self.bytes -= old.bytes;
        }
    }
}
pub struct Store {
    root: PathBuf,
    index: Mutex<Index>,
}

impl Store {
    pub fn open(root: PathBuf) -> Self {
        let mut store = Self {
            root,
            index: Mutex::default(),
        };
        let Ok(files) = fs::read_dir(&store.root) else {
            return store;
        };
        let index = store.index.get_mut().unwrap();
        for file in files.flatten() {
            let name = file.file_name();
            // A forced exit can interrupt an atomic write. Only reclaim our
            // own temporary names, after other processes have had time to finish.
            if let Some((hash, pid)) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".tmp"))
                .and_then(|s| s.split_once('.'))
                && hash.len() == 64
                && hash.bytes().all(|c| c.is_ascii_hexdigit())
                && pid.parse::<u32>().is_ok()
                && file
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().unwrap_or_default() >= Duration::from_secs(86400))
            {
                let _ = fs::remove_file(file.path());
                continue;
            }
            let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".img")) else {
                continue;
            };
            if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(meta) = file.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let bytes = meta.len();
            let created = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if !(1..=MAX_FILE).contains(&bytes) || created.elapsed().unwrap_or_default() >= TTL {
                let _ = fs::remove_file(file.path());
                continue;
            }
            index.files.insert(
                id.to_owned(),
                Entry {
                    bytes,
                    used: created,
                },
            );
            index.bytes += bytes;
        }
        if let Ok(mut index) = store.index.lock() {
            store.make_room(&mut index, 0);
        }
        store
    }
    fn path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.img"))
    }
    fn make_room(&self, index: &mut Index, bytes: u64) -> bool {
        while index.bytes + bytes > MAX_BYTES
            || index.files.len() + usize::from(bytes != 0) > MAX_FILES
        {
            let Some(victim) = index
                .files
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
            else {
                return false;
            };
            if let Err(e) = fs::remove_file(self.path(&victim))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return false;
            }
            index.forget(&victim);
        }
        true
    }

    // Called during dispatch. Never wait on a disk write from the UI.
    pub fn cached(&self, url: &str) -> bool {
        self.index.try_lock().is_ok_and(|i| {
            !i.files.is_empty() && key(url).is_some_and(|k| i.files.contains_key(&k))
        })
    }
    fn read(&self, id: &str) -> Option<Vec<u8>> {
        let (bytes, touch) = {
            let mut index = self.index.lock().ok()?;
            let entry = index.files.get_mut(id)?;
            if entry.used.elapsed().unwrap_or_default() >= TTL {
                return None;
            }
            let touch = entry.used.elapsed().unwrap_or_default() >= Duration::from_secs(86400);
            entry.used = SystemTime::now();
            (entry.bytes, touch)
        };
        // Persist recency at most once per day, without rewriting image bytes.
        if touch && let Ok(f) = File::options().write(true).open(self.path(id)) {
            let _ = f.set_modified(SystemTime::now());
        }
        let mut data = Vec::with_capacity(bytes as usize);
        File::open(self.path(id))
            .ok()?
            .take(bytes + 1)
            .read_to_end(&mut data)
            .ok()?;
        (data.len() as u64 == bytes).then_some(data)
    }
    fn save(&self, id: &str, data: &[u8]) -> std::io::Result<()> {
        let bytes = data.len() as u64;
        if !(1..=MAX_FILE).contains(&bytes) {
            return Ok(());
        }
        let mut index = self.index.lock().unwrap();
        fs::create_dir_all(&self.root)?;
        // Account for replacement only after an atomic rename succeeds.
        if !self.make_room(&mut index, bytes) {
            return Ok(());
        }
        let tmp = self.root.join(format!("{id}.{}.tmp", std::process::id()));
        let mut file = File::create_new(&tmp)?;
        let written = file.write_all(data);
        drop(file);
        if let Err(err) = written.and_then(|_| fs::rename(&tmp, self.path(id))) {
            let _ = fs::remove_file(tmp);
            return Err(err);
        }
        let now = SystemTime::now();
        index.forget(id);
        index.files.insert(id.into(), Entry { bytes, used: now });
        index.bytes += bytes;
        Ok(())
    }
    pub fn load<T>(
        &self,
        url: &str,
        download: impl FnOnce() -> Option<(T, Vec<u8>)>,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Option<T> {
        let Some(id) = key(url) else {
            return download().map(|(image, _)| image);
        };
        if let Some(data) = self.read(&id)
            && let Some(image) = decode(&data)
        {
            return Some(image);
        }
        let (image, data) = download()?;
        let _ = self.save(&id, &data);
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://cdn.7tv.app/emote/abc/1x.webp";
    fn root(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rusterino-{test}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        path
    }
    #[test]
    fn restart_hit_corruption_and_expiry() {
        let path = root("cache");
        let store = Store::open(path.clone());
        let download = || Some((42, vec![42]));
        let decode = |data: &[u8]| (data == [42]).then_some(42);
        assert_eq!(store.load(URL, download, decode), Some(42));
        let store = Store::open(path.clone());
        assert!(store.cached(URL));
        assert_eq!(
            store.load(URL, || panic!("network on hit"), decode),
            Some(42)
        );
        let file = store.path(&key(URL).unwrap());
        fs::write(&file, [0]).unwrap();
        assert_eq!(store.load(URL, download, decode), Some(42));
        assert_eq!(fs::read(&file).unwrap(), [42]);
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() - TTL)
            .unwrap();
        assert!(!Store::open(path.clone()).cached(URL));
        assert!(!file.exists());
        fs::remove_dir(path).unwrap();
    }
    #[test]
    fn disk_is_optional_and_only_for_public_emotes() {
        let path = root("skip");
        let store = Store::open(path.clone());
        for url in [
            "avatar:https://cdn.7tv.app/emote/test",
            "https://static-cdn.jtvnw.net/badges/v1/abc/2",
            "https://example.org/emote",
        ] {
            assert_eq!(store.load(url, || Some((3, vec![1])), |_| None), Some(3));
        }
        assert_eq!(store.load(URL, || None::<(u8, Vec<u8>)>, |_| None), None);
        fs::remove_dir(&path).unwrap();
        fs::write(&path, b"blocked").unwrap();
        assert_eq!(store.load(URL, || Some((42, vec![42])), |_| None), Some(42));
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn evict_least_recently_read_first() {
        let path = root("budget");
        let store = Store::open(path.clone());
        let id = key(URL).unwrap();
        let old = SystemTime::now() - Duration::from_secs(60);
        let mut index = Index::default();
        for (name, used) in [(id.clone(), old), ("recent".into(), SystemTime::now())] {
            index.files.insert(
                name,
                Entry {
                    bytes: MAX_BYTES / 2,
                    used,
                },
            );
        }
        index.bytes = MAX_BYTES;
        assert!(store.make_room(&mut index, 1));
        assert!(!index.files.contains_key(&id));
        assert!(index.files.contains_key("recent"));
        fs::remove_dir(path).unwrap();
    }
}
