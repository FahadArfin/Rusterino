use crate::catalog::{Entry, Provider};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::PathBuf,
};

const MAX_FAVORITES: usize = 128;
const MAX_RECENT: usize = 64;
const RECENT_ROW: usize = 7;
const FILE_LIMIT: u64 = 32 * 1024;

// Persist only opaque identifiers. The same code can refer to different art
// in different channels. Query strings and fragments aren't part of the art.
type Id = [u8; 16];
fn id(entry: &Entry) -> Id {
    let mut hash = Sha256::new();
    hash.update(entry.provider.label());
    hash.update([0]);
    hash.update(&entry.name);
    hash.update([0]);
    hash.update(entry.url.split(['?', '#']).next().unwrap_or_default());
    let mut key = [0; 16];
    key.copy_from_slice(&hash.finalize()[..16]);
    key
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    favorites: Vec<Id>,
    recent: Vec<Id>,
    picked: Vec<Id>,
    // The default instance is memory-only for startup checks.
    #[serde(skip)]
    path: Option<PathBuf>,
}

fn remember(list: &mut Vec<Id>, key: Id) -> bool {
    if list.first() == Some(&key) {
        return false;
    }
    list.retain(|k| *k != key);
    list.insert(0, key);
    list.truncate(MAX_RECENT);
    true
}

impl Library {
    pub fn load() -> Self {
        Self::from_path(crate::auth::dir().join("emote-library.json"))
    }

    fn from_path(path: PathBuf) -> Self {
        let mut library: Self = fs::File::open(&path)
            .ok()
            .and_then(|file| serde_json::from_reader(file.take(FILE_LIMIT)).ok())
            .unwrap_or_default();
        for (list, limit) in [
            (&mut library.favorites, MAX_FAVORITES),
            (&mut library.recent, MAX_RECENT),
            (&mut library.picked, MAX_RECENT),
        ] {
            let mut seen = HashSet::new();
            list.retain(|key| seen.insert(*key));
            list.truncate(limit);
        }
        library.path = Some(path);
        library
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let Ok(bytes) = serde_json::to_vec(self) else {
            return;
        };
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        if fs::write(&tmp, bytes)
            .and_then(|_| fs::rename(&tmp, path))
            .is_err()
        {
            let _ = fs::remove_file(tmp);
        }
    }

    pub fn known(&self, entry: &Entry) -> bool {
        !self.picked.is_empty() && self.picked.contains(&id(entry))
    }

    // Sending an ordinary word that happens to be an emote must not teach
    // autocomplete. Only explicit selections and pasted artwork count.
    pub fn picked(&mut self, entries: &[&Entry]) {
        let mut changed = false;
        for entry in entries {
            let key = id(entry);
            changed |= remember(&mut self.picked, key);
            changed |= remember(&mut self.recent, key);
        }
        if changed {
            self.save();
        }
    }

    pub fn used(&mut self, entry: &Entry) {
        if remember(&mut self.recent, id(entry)) {
            self.save();
        }
    }

    pub fn toggle(&mut self, entry: &Entry) {
        let key = id(entry);
        if let Some(index) = self.favorites.iter().position(|k| *k == key) {
            self.favorites.remove(index);
        } else {
            self.favorites.insert(0, key);
            self.favorites.truncate(MAX_FAVORITES);
        }
        self.save();
    }

    pub fn favorite(&self, entry: &Entry) -> bool {
        !self.favorites.is_empty() && self.favorites.contains(&id(entry))
    }

    pub fn recent(&self, items: &[Entry]) -> Vec<usize> {
        available(&self.recent, items, RECENT_ROW, None)
    }

    pub fn recent_for(&self, items: &[Entry], provider: Option<Provider>) -> Vec<usize> {
        if provider.is_none() {
            return self.recent(items);
        }
        available(&self.recent, items, RECENT_ROW, provider)
    }

    pub fn favorites(&self, items: &[Entry]) -> Vec<usize> {
        available(&self.favorites, items, MAX_FAVORITES, None)
    }
}

fn available(keys: &[Id], items: &[Entry], limit: usize, provider: Option<Provider>) -> Vec<usize> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mut positions: HashMap<Id, usize> = keys
        .iter()
        .copied()
        .enumerate()
        .map(|(i, key)| (key, i))
        .collect();
    let mut visible = vec![None; keys.len()];
    for (index, entry) in items.iter().enumerate() {
        if provider.is_some_and(|p| p != entry.provider) {
            continue;
        }
        if let Some(order) = positions.remove(&id(entry)) {
            visible[order] = Some(index);
            if positions.is_empty() {
                break;
            }
        }
    }
    visible.into_iter().flatten().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> Entry {
        Entry {
            name: format!("Test{n}"),
            url: format!("https://example.invalid/{n}"),
            provider: Provider::Seven,
            channel: true,
        }
    }

    #[test]
    fn recent_filter_precedes_row_limit() {
        let mut lib = Library::default();
        let mut entries: Vec<_> = (0..12).map(entry).collect();
        entries[0].provider = Provider::Ffz;
        for e in &entries {
            lib.used(e);
        }
        assert_eq!(lib.recent_for(&entries, Some(Provider::Ffz)), vec![0]);
        assert_eq!(lib.recent_for(&entries, None), lib.recent(&entries));
    }

    #[test]
    fn available_recents_are_unique_and_ordered() {
        let mut lib = Library::default();
        let entries: Vec<_> = (0..150).map(entry).collect();
        for e in &entries {
            lib.used(e);
            lib.toggle(e);
        }
        assert_eq!(lib.recent.len(), MAX_RECENT);
        assert_eq!(lib.favorites.len(), MAX_FAVORITES);
        lib.used(&entries[142]);
        assert_eq!(
            lib.recent(&entries[..149]),
            vec![142, 148, 147, 146, 145, 144, 143]
        );
        assert_eq!(lib.favorites(&entries[148..]), vec![1, 0]);
        lib.toggle(&entries[148]);
        assert!(!lib.favorite(&entries[148]));
    }

    #[test]
    fn matching_names_do_not_leak_across_providers_or_channels() {
        let mut lib = Library::default();
        lib.toggle(&entry(1));
        let mut other = entry(1);
        other.provider = Provider::Twitch;
        assert!(!lib.favorite(&other));
        other.provider = Provider::Seven;
        other.url = entry(2).url;
        assert!(!lib.favorite(&other));
    }

    #[test]
    fn local_roundtrip_and_corrupt_file_fallback() {
        let path =
            std::env::temp_dir().join(format!("rusterino-library-{}.json", std::process::id()));
        fs::write(&path, b"bad json").unwrap();
        let mut lib = Library::from_path(path.clone());
        assert!(lib.recent.is_empty());
        let mut e = entry(7);
        e.url.push_str("?private=secret");
        lib.picked(&[&e]);
        lib.toggle(&e);
        let data = fs::read_to_string(&path).unwrap();
        assert!(!data.contains("secret") && !data.contains("https"));
        let restored = Library::from_path(path.clone());
        assert!(restored.favorite(&entry(7)));
        assert!(restored.known(&entry(7)));
        assert_eq!(restored.recent(&[entry(7)]), vec![0]);
        fs::remove_file(path).unwrap();
    }
}
