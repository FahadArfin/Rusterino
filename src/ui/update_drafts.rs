//! Encrypted, single-use handoff between versions. Only a random identifier
//! appears in the new process command line. No automatic sending or history.
use super::*;
use std::{fs, io::Write, path::PathBuf};

const PREFIX: &str = "--update-drafts=";
const FAIL: &str = "Could not protect drafts • update cancelled";
const RESTORE: &str = "Draft recovery failed • encrypted file kept in Rusterino folder";
type Drafts = Vec<(usize, String, String)>;

fn nonce() -> Result<u128> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| FAIL)?;
    Ok(u128::from_le_bytes(bytes))
}

fn path(id: u128) -> PathBuf {
    auth::dir().join(format!("update-{id:032x}.drafts"))
}

pub(super) fn take_id(args: &mut Vec<String>) -> Option<u128> {
    let id = args.last()?.strip_prefix(PREFIX)?.parse().ok()?;
    args.pop();
    Some(id)
}

fn save(root: &std::path::Path, drafts: &Drafts) -> Result<()> {
    let bytes = serde_json::to_vec(drafts).map_err(|_| FAIL)?;
    let protected = auth::protect(&bytes, true).map_err(|_| FAIL)?;
    let mut file = fs::File::create_new(root).map_err(|_| FAIL)?;
    if file
        .write_all(&protected)
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = fs::remove_file(root);
        return Err(FAIL);
    }
    Ok(())
}

fn load(file: &std::path::Path) -> Result<Drafts> {
    let data = fs::read(file).map_err(|_| RESTORE)?;
    let plain = auth::protect(&data, false).map_err(|_| RESTORE)?;
    serde_json::from_slice(&plain).map_err(|_| RESTORE)
}

impl App {
    pub(super) unsafe fn draft_snapshot(&self) -> Drafts {
        let mut drafts = Vec::new();
        for (i, room) in self.rooms.iter().enumerate() {
            if room.replay.is_some() {
                continue;
            }
            for source in room.sources() {
                let text = if i == self.active && source.site == room.site {
                    read(self.input)
                } else {
                    source.draft.clone()
                };
                if !text.is_empty() {
                    drafts.push((source.site as usize, source.name.clone(), text));
                }
            }
        }
        drafts
    }

    pub(super) unsafe fn install_update(&self, bytes: &[u8], mut args: Vec<String>) -> Result<()> {
        let drafts = self.draft_snapshot();
        if drafts.is_empty() {
            return crate::update::install(bytes, &args);
        }
        let id = nonce()?;
        let file = path(id);
        save(&file, &drafts)?;
        args.push(format!("{PREFIX}{id}"));
        let result = crate::update::install(bytes, &args);
        if result.is_err() {
            let _ = fs::remove_file(file);
        }
        result
    }

    pub(super) unsafe fn apply_drafts(&mut self, drafts: Drafts) -> Result<()> {
        let mut missing = false;
        for (site, name, text) in drafts {
            let found = self.rooms.iter_mut().find_map(|room| {
                if room.site as usize == site && room.name == name {
                    return Some(&mut room.draft);
                }
                room.linked
                    .iter_mut()
                    .find(|s| s.site as usize == site && s.name == name)
                    .map(|s| &mut s.draft)
            });
            if let Some(draft) = found {
                *draft = text;
            } else {
                missing = true;
            }
        }
        if let Some(room) = self.rooms.get(self.active) {
            set(self.input, &room.draft);
            SendMessageW(self.input, 0xb1, room.draft.encode_utf16().count(), -1);
        }
        if missing { Err(RESTORE) } else { Ok(()) }
    }

    pub(super) unsafe fn recover_drafts(&mut self, id: u128) -> Result<()> {
        let file = path(id);
        self.apply_drafts(load(&file)?)?;
        fs::remove_file(file).map_err(|_| "Drafts restored • encrypted backup kept")?;
        Ok(())
    }
}

#[test]
fn encrypted_handoff() {
    let id = nonce().unwrap();
    let file = std::env::temp_dir().join(format!("test-{id}.drafts"));
    let drafts = vec![
        (0, "demo".into(), "private draft 😄".into()),
        (1, "demo".into(), "another draft".into()),
    ];
    save(&file, &drafts).unwrap();
    assert!(!String::from_utf8_lossy(&fs::read(&file).unwrap()).contains("private draft"));
    assert_eq!(load(&file).unwrap(), drafts);
    fs::remove_file(file).unwrap();
    let mut args = vec!["twitch:demo".into(), format!("{PREFIX}{id}")];
    assert_eq!(take_id(&mut args), Some(id));
    assert_eq!(args, ["twitch:demo"]);
}
