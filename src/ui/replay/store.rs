//! VOD files contain a fixed download time, a replaceable playhead and gzip chat rows.
//! Local imports never enter this directory.
use super::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::{fs, path::Path, sync::Weak, time::Duration};

const TTL: u64 = 30 * 86400;
const MAGIC: &[u8; 4] = b"RV01";
const POSITION: u64 = 12;
const SAVE_INTERVAL: Duration = Duration::from_secs(30);

fn root() -> PathBuf {
    auth::dir().join("vod-cache")
}

pub(super) fn path(id: &str) -> PathBuf {
    root().join(format!("{id}.vod"))
}

fn header(f: &mut File) -> io::Result<u64> {
    let mut b = [0; 12];
    f.read_exact(&mut b)?;
    if &b[..4] != MAGIC {
        return Err(io::Error::other("Unknown replay format"));
    }
    Ok(u64::from_le_bytes(b[4..].try_into().unwrap()))
}
fn fresh(created: u64, now: u64) -> bool {
    now.saturating_sub(created) < TTL
}
pub(super) fn available(path: &Path) -> bool {
    File::open(path)
        .and_then(|mut f| header(&mut f))
        .is_ok_and(|stamp| fresh(stamp, auth::now()))
}

pub(crate) fn cleanup() {
    let _ = thread::Builder::new().spawn(|| prune(&root(), auth::now()));
}
fn prune(dir: &Path, now: u64) {
    let Ok(files) = fs::read_dir(dir) else { return };
    for entry in files.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((id, ext)) = name.split_once('.') else {
            continue;
        };
        if id.parse::<u64>().is_err() || !matches!(ext, "vod" | "part") {
            continue;
        }
        let stamp = File::open(&path)
            .and_then(|mut f| header(&mut f))
            .or_else(|_| {
                Ok::<_, io::Error>(
                    entry
                        .metadata()?
                        .modified()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
                )
            });
        if stamp.is_ok_and(|t| !fresh(t, now)) {
            let _ = fs::remove_file(&path);
        }
    }
}

// Keep the position with the chat so pruning or replacing the file also retires
// its bookmark, even when a previous copy is open in another window.
pub(super) struct Bookmark {
    file: File,
    pub(super) position: u32,
    saved: u32,
    last: Instant,
}
impl Bookmark {
    fn new(file: File, position: u32) -> Self {
        Self {
            file,
            position,
            saved: position,
            last: Instant::now(),
        }
    }
    pub(super) fn checkpoint(&mut self, ms: u32, force: bool) {
        self.position = ms;
        if self.saved == ms || (!force && self.last.elapsed() < SAVE_INTERVAL) {
            return;
        }
        self.last = Instant::now();
        if self
            .file
            .seek(SeekFrom::Start(POSITION))
            .and_then(|_| self.file.write_all(&ms.to_le_bytes()))
            .is_ok()
        {
            self.saved = ms;
        }
    }
}
impl Drop for Bookmark {
    fn drop(&mut self) {
        self.checkpoint(self.position, true)
    }
}

fn check(owner: &Weak<()>) -> io::Result<()> {
    if owner.strong_count() == 0 {
        return Err(io::Error::other("Replay closed"));
    }
    Ok(())
}

pub(super) fn restore(path: &Path, owner: &Weak<()>, now: u64) -> io::Result<Archive> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    if !fresh(header(&mut file)?, now) {
        return Err(io::Error::other("Expired replay"));
    }
    let mut b = [0; 4];
    file.read_exact(&mut b)?;
    let position = u32::from_le_bytes(b);
    let mut builder = Builder::new()?;
    let mut reader = BufReader::new(GzDecoder::new(&file));
    let mut line = Vec::new();
    while !reader.fill_buf()?.is_empty() {
        check(owner)?;
        reader.read_exact(&mut b)?;
        line.clear();
        (&mut reader)
            .take(128 * 1024)
            .read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(io::Error::other("Invalid replay row"));
        }
        builder.push(Some((
            u32::from_le_bytes(b),
            serde_json::from_slice(&line)?,
        )))?;
    }
    let mut archive = builder.finish()?;
    archive.bookmark = Some(Bookmark::new(file, position.min(archive.end())));
    Ok(archive)
}
pub(super) fn save(
    path: &Path,
    archive: &mut Archive,
    owner: &Weak<()>,
    now: u64,
) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("No cache folder"))?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        "{}.part",
        getrandom::u64().map_err(|_| io::Error::other("Random ID unavailable"))?
    ));
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| -> io::Result<()> {
        file.write_all(MAGIC)?;
        file.write_all(&now.to_le_bytes())?;
        file.write_all(&0u32.to_le_bytes())?;
        let mut out = BufWriter::new(GzEncoder::new(&mut file, Compression::fast()));
        let mut line = Vec::new();
        let mut pos = None;
        for &(ms, offset) in &archive.index {
            check(owner)?;
            if pos != Some(offset) {
                archive.input.seek(SeekFrom::Start(offset as u64))?;
            }
            line.clear();
            let len = archive.input.read_until(b'\n', &mut line)?;
            pos = Some(offset + len as u32);
            out.write_all(&ms.to_le_bytes())?;
            out.write_all(&line)?;
        }
        out.into_inner().map_err(|e| e.into_error())?.finish()?;
        check(owner)?;
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if let Err(e) = result {
        drop(file);
        let _ = fs::remove_file(temp);
        return Err(e);
    }
    archive.bookmark = Some(Bookmark::new(file, 0));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    struct Fixture {
        dir: PathBuf,
        owner: Arc<()>,
    }
    impl Fixture {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("rusterino-vod-{}", getrandom::u64().unwrap()));
            fs::create_dir(&dir).unwrap();
            Self {
                dir,
                owner: Arc::new(()),
            }
        }
        fn weak(&self) -> Weak<()> {
            Arc::downgrade(&self.owner)
        }
        fn sample(&self) -> Archive {
            load(
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("replay-sample.txt"),
                self.weak(),
            )
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
    #[test]
    fn cached_link_resumes_paused_without_a_downloader() {
        let f = Fixture::new();
        let path = f.dir.join("123.vod");
        let mut a = f.sample();
        assert!(a.bookmark.is_none());
        save(&path, &mut a, &f.weak(), auth::now()).unwrap();
        let mut original = VecDeque::new();
        a.advance(12500, 10, &mut original).unwrap();
        a.bookmark.as_mut().unwrap().checkpoint(12500, false);
        drop(a);
        let (tx, _) = channel();
        let archive = download::cached(
            "123".into(),
            f.dir.join("missing-helper"),
            false,
            path.clone(),
            f.weak(),
            tx,
        )
        .unwrap();
        assert!(!f.dir.join("missing-helper").exists());
        let (tx, rx) = sync_channel(1);
        tx.send(Ok(archive)).ok().unwrap();
        let mut room = Room::with_channels(
            Site::Twitch,
            "VOD Replay".into(),
            sync_channel(1).0,
            sync_channel(1).1,
        );
        room.replay = Some(Replay {
            pending: Some(rx),
            ..Default::default()
        });
        let now = Instant::now();
        room.poll_replay(now);
        room.poll_replay(now + Duration::from_secs(10));
        assert_eq!(room.replay.as_ref().unwrap().shown, 12500);
        assert_eq!(room.lines.len(), original.len());
        assert_eq!(
            room.lines.back().unwrap().text,
            original.back().unwrap().text
        );
        room.seek_replay(7000, false, now).unwrap();
        assert_eq!(
            restore(&path, &f.weak(), auth::now())
                .unwrap()
                .bookmark
                .unwrap()
                .position,
            7000
        );
    }
    #[test]
    fn thirty_days_from_download_even_when_reopened() {
        let f = Fixture::new();
        let first = f.dir.join("1.vod");
        let second = f.dir.join("2.vod");
        let mut a = f.sample();
        save(&first, &mut a, &f.weak(), 100).unwrap();
        save(&second, &mut a, &f.weak(), 101).unwrap();
        drop(a);
        let mut replay = restore(&first, &f.weak(), 99 + TTL).unwrap();
        replay.bookmark.as_mut().unwrap().checkpoint(2000, true);
        drop(replay);
        assert!(restore(&first, &f.weak(), 100 + TTL).is_err());
        let unrelated = f.dir.join("notes.txt");
        fs::copy(&first, &unrelated).unwrap();
        prune(&f.dir, 100 + TTL);
        assert!(!first.exists());
        assert!(second.exists());
        assert!(unrelated.exists());
    }
    #[test]
    fn interrupted_and_corrupt_files_are_not_replayed() {
        let f = Fixture::new();
        let path = f.dir.join("123.vod");
        let mut a = f.sample();
        assert!(save(&path, &mut a, &Weak::new(), 100).is_err());
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 0);
        save(&path, &mut a, &f.weak(), 100).unwrap();
        drop(a);
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 4).unwrap();
        assert!(restore(&path, &f.weak(), 101).is_err());
    }
}
