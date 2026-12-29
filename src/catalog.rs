use crate::chat::Site;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Provider {
    Twitch,
    Seven,
    Bttv,
    Ffz,
    Kick,
    YouTube,
    Emoji,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Twitch => "Twitch",
            Self::Seven => "7TV",
            Self::Bttv => "BTTV",
            Self::Ffz => "FFZ",
            Self::Kick => "Kick",
            Self::YouTube => "YouTube",
            Self::Emoji => "Emoji",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub url: String,
    pub provider: Provider,
    pub channel: bool,
}

const MAX_OBSERVED: usize = 512;

/// One room's metadata. Images are loaded separately, only for visible cells.
#[derive(Default)]
pub struct Catalog {
    pub items: Vec<Entry>,
    pub revision: u64,
    // Preserve case-sensitive emote codes, but cache normalized names for searches.
    index: HashMap<Provider, HashMap<String, usize>>,
    folded: Vec<String>,
    observed: VecDeque<usize>,
}

impl Catalog {
    fn insert(&mut self, entry: Entry, observed: bool) -> bool {
        if entry.name.is_empty() || entry.url.is_empty() || entry.name.contains(char::is_control) {
            return false;
        }
        if let Some(&i) = self
            .index
            .get(&entry.provider)
            .and_then(|names| names.get(&entry.name))
        {
            // An IRC emote may arrive before the network catalog identifies its scope.
            if observed {
                return false;
            }
            let old = &self.items[i];
            if let Some(pos) = self.observed.iter().position(|&slot| slot == i) {
                self.observed.remove(pos);
            } else if old.channel && !entry.channel {
                return false;
            }
            if *old == entry {
                return false;
            }
            self.items[i] = entry;
            return true;
        }

        let slot = if observed && self.observed.len() == MAX_OBSERVED {
            let i = self.observed.pop_front().unwrap();
            let old = &self.items[i];
            self.index.get_mut(&old.provider).unwrap().remove(&old.name);
            i
        } else {
            self.items.len()
        };
        if observed {
            self.observed.push_back(slot);
        }
        self.index
            .entry(entry.provider)
            .or_default()
            .insert(entry.name.clone(), slot);
        let folded = entry.name.to_lowercase();
        if slot == self.items.len() {
            self.items.push(entry);
            self.folded.push(folded);
        } else {
            self.items[slot] = entry;
            self.folded[slot] = folded;
        }
        true
    }

    pub fn extend(&mut self, entries: Vec<Entry>) {
        let mut changed = false;
        for entry in entries {
            changed |= self.insert(entry, false)
        }
        if changed {
            self.revision += 1
        }
    }

    pub fn observe(&mut self, icons: &HashMap<String, String>, site: Site) {
        let provider = match site {
            Site::Twitch => Provider::Twitch,
            Site::Kick => Provider::Kick,
            Site::YouTube => Provider::YouTube,
        };
        let mut changed = false;
        for (name, url) in icons {
            if name.len() > 256
                || url.len() > 1024
                || self
                    .index
                    .get(&provider)
                    .is_some_and(|map| map.contains_key(name))
            {
                continue;
            }
            changed |= self.insert(
                Entry {
                    name: name.clone(),
                    url: url.clone(),
                    provider,
                    channel: true,
                },
                true,
            );
        }
        if changed {
            self.revision += 1
        }
    }

    /// Returned indices are valid until the catalog revision changes.
    pub fn matches(&self, query: &str, provider: Option<Provider>) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let mut results: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                (provider.is_none_or(|p| p == e.provider) && self.folded[i].contains(&query))
                    .then_some(i)
            })
            .collect();
        let rank = |i: usize| {
            let e = &self.items[i];
            (
                !self.folded[i].starts_with(&query),
                !e.channel,
                &self.folded[i],
                &e.name,
                e.provider,
            )
        };
        results.sort_unstable_by(|&a, &b| rank(a).cmp(&rank(b)));
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(name: &str, provider: Provider, channel: bool) -> Entry {
        Entry {
            name: name.into(),
            provider,
            channel,
            url: format!("https://example.com/{name}/{channel}"),
        }
    }
    #[test]
    fn scope_and_identity() {
        let mut catalog = Catalog::default();
        let channel = entry("Cat", Provider::Seven, true);
        let global = entry("Cat", Provider::Seven, false);
        catalog.extend(vec![
            global.clone(),
            channel.clone(),
            entry("cat", Provider::Seven, true),
            entry("Cat", Provider::Bttv, true),
        ]);
        catalog.extend(vec![global, channel.clone()]);
        assert_eq!(catalog.items.len(), 3);
        assert_eq!(catalog.items[0], channel);
        assert_eq!(catalog.revision, 1);
    }
    #[test]
    fn ranked_search() {
        let mut catalog = Catalog::default();
        catalog.extend(vec![
            entry("PogA", Provider::Seven, false),
            entry("pOGZ", Provider::Bttv, true),
            entry("POGY", Provider::Ffz, true),
            entry("aPOG", Provider::Seven, true),
        ]);
        assert_eq!(catalog.matches(" PoG ", None), vec![2, 1, 0, 3]);
        assert_eq!(catalog.matches("pog", Some(Provider::Seven)), vec![0, 3]);
        assert_eq!(catalog.matches("", Some(Provider::Seven)), vec![3, 0]);
        assert!(catalog.matches("abc", None).is_empty());
    }
    #[test]
    fn observed_icons_are_bounded_and_catalog_entries_survive() {
        let mut catalog = Catalog::default();
        let icons = HashMap::from([("Kappa".into(), "https://example.com/k".into())]);
        catalog.observe(&icons, Site::Twitch);
        catalog.observe(&icons, Site::Twitch);
        assert_eq!(catalog.revision, 1);
        let global = entry("Kappa", Provider::Twitch, false);
        catalog.extend(vec![global.clone()]);
        for i in 0..=MAX_OBSERVED {
            catalog.observe(
                &HashMap::from([(format!("T{i}"), "https://example.com/e".into())]),
                Site::Twitch,
            );
        }
        assert_eq!(catalog.items.len(), MAX_OBSERVED + 1);
        assert_eq!(catalog.items[0], global);
        assert!(catalog.matches("T0", None).is_empty());
        assert_eq!(catalog.matches(&format!("T{MAX_OBSERVED}"), None).len(), 1);
    }
}
