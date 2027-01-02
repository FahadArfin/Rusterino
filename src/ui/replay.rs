//! Read-only Twitch chat replay with an independent, monotonic clock.
mod download;
mod store;
use super::*;
use serde::{
    Deserialize, Serialize,
    de::{self, SeqAccess, Visitor},
};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::PathBuf,
};
pub(super) use store::cleanup;
use windows_sys::Win32::UI::Controls::Dialogs::*;

fn timestamp(text: &str) -> Option<u32> {
    let mut seconds = 0u32;
    for (i, part) in text.trim().split(':').enumerate() {
        if i > 2 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = part.parse::<u32>().ok()?;
        if i > 0 && n >= 60 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(n)?;
    }
    seconds.checked_mul(1000)
}

fn display(ms: u32) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[derive(Deserialize, Serialize)]
struct Row {
    name: String,
    text: String,
    color: u32,
    icons: Vec<(String, String)>,
}

fn comment(v: serde_json::Value) -> Option<(u32, Row)> {
    let t = v["content_offset_seconds"].as_f64()?;
    if !(0.0..=4294967.0).contains(&t) {
        return None;
    }
    let user = &v["commenter"];
    let name = user["display_name"]
        .as_str()
        .or_else(|| user["name"].as_str())?;
    let m = &v["message"];
    let text = m["body"].as_str()?;
    let color = m["user_color"]
        .as_str()
        .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
        .unwrap_or(0)
        & 0xffffff;
    let icons = m["fragments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let id = f["emoticon"]["emoticon_id"].as_str()?;
            let token = f["text"].as_str()?;
            (id.len() <= 100
                && token.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            .then(|| (token.into(), id.into()))
        })
        .take(50)
        .collect();
    Some((
        (t * 1000.).round() as u32,
        Row {
            name: name.into(),
            text: text.into(),
            color,
            icons,
        },
    ))
}

fn text_row(line: &str) -> Option<(u32, Row)> {
    let (time, body) = line
        .trim_start_matches('\u{feff}')
        .trim()
        .strip_prefix('[')?
        .split_once(']')?;
    let (name, text) = body.trim().split_once(": ")?;
    Some((
        timestamp(time)?,
        Row {
            name: name.trim().into(),
            text: text.into(),
            color: 0,
            icons: vec![],
        },
    ))
}

// Stream large exports one comment at a time. Keep only two u32s per message
// and a bounded chat window in RAM. Windows removes the spool on handle close.
struct Archive {
    bookmark: Option<store::Bookmark>,
    index: Vec<(u32, u32)>,
    input: BufReader<File>,
    next: usize,
}
struct Builder {
    index: Vec<(u32, u32)>,
    output: BufWriter<File>,
    offset: u32,
}
impl Builder {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "rusterino-{}-{}.tmp",
            std::process::id(),
            getrandom::u64().map_err(|_| io::Error::other("Random ID unavailable"))?
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(0x04000000)
            .open(path)?; // FILE_FLAG_DELETE_ON_CLOSE
        Ok(Self {
            index: vec![],
            output: BufWriter::new(file),
            offset: 0,
        })
    }
    fn push(&mut self, item: Option<(u32, Row)>) -> io::Result<()> {
        let Some((ms, row)) = item else { return Ok(()) };
        if row.name.is_empty()
            || row.name.len() > 256
            || row.text.is_empty()
            || row.text.len() > 8192
        {
            return Ok(());
        }
        if self.index.len() >= 1_000_000 || self.offset > 512 * 1024 * 1024 {
            return Err(io::Error::other("Export too large"));
        }
        self.index.push((ms, self.offset));
        let mut bytes = serde_json::to_vec(&row)?;
        bytes.push(b'\n');
        self.output.write_all(&bytes)?;
        self.offset += bytes.len() as u32;
        Ok(())
    }
    fn finish(mut self) -> io::Result<Archive> {
        if self.index.is_empty() {
            return Err(io::Error::other("Empty chat"));
        }
        self.index.sort_unstable();
        let mut file = self.output.into_inner().map_err(|e| e.into_error())?;
        file.rewind()?;
        Ok(Archive {
            bookmark: None,
            index: self.index,
            input: BufReader::new(file),
            next: 0,
        })
    }
}

#[derive(Deserialize)]
struct Export {
    comments: Archive,
}
impl<'de> Deserialize<'de> for Archive {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Rows;
        impl<'de> Visitor<'de> for Rows {
            type Value = Archive;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("Twitch comments")
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Archive, A::Error> {
                let mut b = Builder::new().map_err(de::Error::custom)?;
                while let Some(v) = seq.next_element()? {
                    b.push(comment(v)).map_err(de::Error::custom)?;
                }
                b.finish().map_err(de::Error::custom)
            }
        }
        d.deserialize_seq(Rows)
    }
}
// Stop background indexing as soon as the replay tab closes.
struct ImportFile(File, std::sync::Weak<()>);
impl Read for ImportFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.strong_count() == 0 {
            return Err(io::Error::other("Replay closed"));
        }
        self.0.read(buf)
    }
}
fn load(path: PathBuf, owner: std::sync::Weak<()>) -> io::Result<Archive> {
    let mut file = BufReader::new(ImportFile(File::open(&path)?, owner));
    if file.fill_buf()?.starts_with(&[239, 187, 191]) {
        file.consume(3);
    }
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("json"))
    {
        return Ok(serde_json::from_reader::<_, Export>(file)?.comments);
    }
    let mut builder = Builder::new()?;
    let mut line = String::new();
    while (&mut file).take(65537).read_line(&mut line)? != 0 {
        if line.len() > 65536 {
            return Err(io::Error::other("Invalid text export"));
        }
        builder.push(text_row(&line))?;
        line.clear();
    }
    builder.finish()
}
impl Archive {
    fn end(&self) -> u32 {
        self.index.last().map_or(0, |p| p.0)
    }
    fn advance(&mut self, ms: u32, limit: usize, lines: &mut VecDeque<Line>) -> io::Result<usize> {
        let end = self.index.partition_point(|p| p.0 <= ms);
        let start = self.next.max(end.saturating_sub(limit));
        let mut buf = String::new();
        let mut pos = None;
        for i in start..end {
            if pos != Some(self.index[i].1) {
                self.input.seek(SeekFrom::Start(self.index[i].1 as u64))?;
            }
            buf.clear();
            let bytes = self.input.read_line(&mut buf)?;
            pos = Some(self.index[i].1 + bytes as u32);
            let row: Row = serde_json::from_str(&buf)?;
            let icons = row
                .icons
                .into_iter()
                .map(|(token, id)| {
                    (
                        token,
                        format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/1.0"),
                    )
                })
                .collect();
            lines.push_back(Line {
                seq: i as u64 + 1,
                name: row.name,
                text: row.text,
                color: row.color,
                icons,
                origin: Some(Site::Twitch),
                ..Default::default()
            });
            if lines.len() > limit {
                lines.pop_front();
            }
        }
        self.next = end;
        Ok(end - start)
    }
}

#[derive(Default)]
pub(super) struct Replay {
    _owner: std::sync::Arc<()>,
    vod_id: Option<String>,
    pending: Option<Receiver<Result<Archive>>>,
    progress: Option<Receiver<&'static str>>,
    archive: Option<Archive>,
    base: u32,
    running: Option<Instant>,
    shown: u32,
}
impl Replay {
    pub(super) fn shutdown(&mut self) {
        let ms = self.position(Instant::now());
        if let Some(book) = self.archive.as_mut().and_then(|a| a.bookmark.as_mut()) {
            book.checkpoint(ms, true);
        }
        // Allow the worker to reap a running downloader and remove its temporary JSON.
        if let Some(rx) = self.pending.take() {
            self._owner = Default::default();
            let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
        }
    }
    fn position(&self, now: Instant) -> u32 {
        let elapsed = self.running.map_or(0, |start| {
            now.saturating_duration_since(start)
                .as_millis()
                .min(u32::MAX as u128) as u32
        });
        self.base
            .saturating_add(elapsed)
            .min(self.archive.as_ref().map_or(0, Archive::end))
    }
    pub(super) unsafe fn paint(&self, dc: HDC, w: i32) {
        let y = chrome::HEIGHT;
        rect(dc, 0, y, w, 36, PANEL);
        let ready = self.archive.is_some();
        let action = if self.running.is_some() {
            "Pause"
        } else if self.shown > 0 && self.archive.as_ref().is_some_and(|a| self.shown < a.end()) {
            "Resume"
        } else {
            "Play"
        };
        for (x, width, text) in [
            (0, 66, action),
            (66, 48, "−5s"),
            (114, 48, "+5s"),
            (w - 66, 66, "Open…"),
        ] {
            label(
                dc,
                x,
                y,
                width,
                36,
                text,
                if ready || x == w - 66 { ACCENT } else { MUTED },
                true,
            );
        }
        let mut clock = display(self.shown);
        let unsaved =
            self.vod_id.is_some() && self.archive.as_ref().is_some_and(|a| a.bookmark.is_none());
        if unsaved && w >= 430 {
            clock += "  •  Not saved";
        } else if w >= 430
            && let Some(a) = &self.archive
        {
            clock += &format!("  /  {}", display(a.end()));
        }
        label(
            dc,
            162,
            y,
            w - 228,
            36,
            &clock,
            if unsaved { ACCENT } else { WHITE },
            true,
        );
    }
}
impl Room {
    pub(super) fn poll_replay(&mut self, now: Instant) -> bool {
        let before = self.visible_len();
        self.arrivals = 0;
        let Some(r) = self.replay.as_mut() else {
            return false;
        };
        let mut dirty = false;
        if let Some(progress) = &r.progress
            && let Some(msg) = progress.try_iter().last()
        {
            self.status = msg.into();
            dirty = true;
        }
        if let Some(rx) = &r.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return dirty,
                Ok(Ok(a)) => {
                    r.base = a.bookmark.as_ref().map_or(0, |b| b.position);
                    r.archive = Some(a);
                    self.status = "Press Play or enter a time below".into();
                }
                Ok(Err(e)) => self.status = e.into(),
                _ => self.status = "Replay worker stopped".into(),
            }
            r.pending = None;
            r.progress = None;
            dirty = true;
        }
        let ms = r.position(now);
        let Some(a) = &mut r.archive else {
            return dirty;
        };
        dirty |= ms / 1000 != r.shown / 1000;
        r.shown = ms;
        if ms >= a.end() && r.running.is_some() {
            r.running = None;
            r.base = ms;
            dirty = true;
        }
        if let Some(book) = a.bookmark.as_mut() {
            book.checkpoint(ms, r.running.is_none());
        }
        match a.advance(ms, self.limit, &mut self.lines) {
            Ok(0) => return dirty,
            Ok(n) => self.arrivals = n,
            Err(_) => {
                r.archive = None;
                r.running = None;
                self.lines.clear();
                self.status = "Chat read failed • Reopen the file".into();
                return true;
            }
        }
        if !self.reduced.is_empty() {
            self.refresh_spam();
        }
        self.advance_scroll(before, now);
        true
    }
    fn seek_replay(&mut self, at: u32, play: bool, now: Instant) -> Result<()> {
        let r = self.replay.as_mut().ok_or("Open a replay first")?;
        let a = r
            .archive
            .as_mut()
            .ok_or("Open a chat export and wait for it to load")?;
        if at > a.end() {
            return Err("Time is past the last chat message");
        }
        a.next = 0;
        r.base = at;
        r.running = play.then_some(now);
        self.lines.clear();
        self.held.clear();
        self.scroll = Default::default();
        self.glide = Default::default();
        self.poll_replay(now);
        Ok(())
    }
}
impl App {
    pub(super) fn replaying(&self) -> bool {
        self.rooms
            .get(self.active)
            .is_some_and(|r| r.replay.is_some())
    }
    pub(super) unsafe fn try_vod(&mut self, text: &str) -> bool {
        let Some(parsed) = download::parse(text) else {
            return false;
        };
        match parsed {
            Err(e) => self.say(e),
            Ok(_) if self.link_to.is_some() => self.say("Open a VOD in its own tab with Ctrl+T"),
            Ok(id) => self.begin_replay(Some(id)),
        }
        true
    }
    pub(super) unsafe fn open_replay(&mut self) {
        self.begin_replay(None)
    }
    unsafe fn begin_replay(&mut self, vod: Option<String>) {
        let existing = self.rooms.iter().position(|r| r.replay.is_some());
        if existing.is_none() && self.source_count() >= 8 {
            self.say("Close a chat first • 8 channels maximum");
            return;
        }
        if existing.is_some_and(|i| {
            self.rooms[i]
                .replay
                .as_ref()
                .is_some_and(|r| r.pending.is_some())
        }) {
            self.say("Replay is loading • Close the replay tab to cancel");
            return;
        }
        if let (Some(i), Some(id)) = (existing, &vod)
            && self.rooms[i]
                .replay
                .as_ref()
                .is_some_and(|r| r.archive.is_some() && r.vod_id.as_ref() == Some(id))
        {
            self.select(i);
            set(self.input, "");
            return;
        }
        let vod_id = vod.clone();
        let (progress, updates) = channel();
        let task: Box<dyn FnOnce(std::sync::Weak<()>) -> Result<Archive> + Send> = if let Some(id) =
            vod
        {
            let dir = download::directory();
            let cache = store::path(&id);
            let install = !store::available(&cache) && !download::installed(&dir);
            if install {
                let prompt = wide(
                    "Download TwitchDownloaderCLI 1.56.7 from lay295/TwitchDownloader on GitHub (38 MiB once)?\n\nRusterino verifies and runs this third-party helper to fetch public chat by video ID. No saved login is passed. Only download chat you have permission to use.",
                );
                if MessageBoxW(
                    self.hw,
                    prompt.as_ptr(),
                    wide("Enable Twitch VOD chat downloads?").as_ptr(),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) != IDYES
                {
                    return;
                }
            }
            Box::new(move |weak| download::cached(id, dir, install, cache, weak, progress))
        } else {
            let mut path = vec![0u16; 32768];
            let filter = wide("Twitch chat exports (*.json, *.txt)\0*.json;*.txt\0");
            let title = wide("Open Twitch replay • TwitchDownloader JSON or timestamped text");
            let mut dlg = OPENFILENAMEW {
                lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
                hwndOwner: self.hw,
                lpstrFile: path.as_mut_ptr(),
                nMaxFile: path.len() as u32,
                lpstrFilter: filter.as_ptr(),
                lpstrTitle: title.as_ptr(),
                Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
                ..Default::default()
            };
            if GetOpenFileNameW(&mut dlg) == 0 {
                return;
            }
            let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
            let path = PathBuf::from(std::ffi::OsString::from_wide(&path[..len]));
            Box::new(move |weak| {
                load(path, weak).map_err(|_| "Could not read chat • Open a timestamped export")
            })
        };
        let (tx, rx) = sync_channel(1);
        let owner = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&owner);
        if thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(task(weak));
            })
            .is_err()
        {
            self.say("Could not start chat importer");
            return;
        }
        let mut room = Room::with_channels(
            Site::Twitch,
            "VOD Replay".into(),
            sync_channel(1).0,
            sync_channel(1).1,
        );
        room.limit = self.prefs.limit;
        room.status = "Opening Twitch chat…".into();
        room.replay = Some(Replay {
            _owner: owner,
            vod_id,
            pending: Some(rx),
            progress: Some(updates),
            ..Default::default()
        });
        self.stash();
        let index = if let Some(i) = existing {
            self.rooms[i] = room;
            i
        } else {
            self.rooms.push(room);
            self.rooms.len() - 1
        };
        self.select(index);
    }
    pub(super) unsafe fn replay_control(&mut self, button: Option<i32>, w: i32) {
        let x = button.unwrap_or(0);
        if x >= w - 66 {
            self.open_replay();
            return;
        }
        let input = read(self.input);
        if button.is_none() && self.try_vod(&input) {
            return;
        }
        let now = Instant::now();
        let room = &mut self.rooms[self.active];
        let Some(r) = &mut room.replay else { return };
        let Some(a) = &r.archive else {
            self.say("Wait for a chat export to load");
            return;
        };
        let ms = r.position(now);
        let playing = r.running.is_some();
        let end = a.end();
        let (target, run) = if button.is_none() && !input.trim().is_empty() {
            let Some(t) = timestamp(&input) else {
                self.say("Enter H:MM:SS, MM:SS or seconds");
                return;
            };
            (t, true)
        } else if x < 66 && ms < end {
            r.base = ms;
            r.running = (!playing).then_some(now);
            room.poll_replay(now);
            self.update();
            return;
        } else if x < 66 {
            (0, true)
        } else if x < 114 {
            (ms.saturating_sub(5000), playing)
        } else if x < 162 {
            (ms.saturating_add(5000).min(end), playing)
        } else {
            SetFocus(self.input);
            return;
        };
        if let Err(e) = room.seek_replay(target, run, now) {
            self.say(e);
            return;
        }
        self.selection = Default::default();
        self.notice.clear();
        if button.is_none() {
            set(self.input, "");
            room.draft.clear();
        }
        self.update();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn sample_can_be_opened_and_cancelled() {
        let owner = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&owner);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("replay-sample.txt");
        let archive = load(path.clone(), weak.clone()).unwrap();
        assert_eq!(archive.end(), 30_000);
        drop(owner);
        assert!(load(path, weak).is_err());
    }
    #[test]
    fn parses_elapsed_time_only() {
        assert_eq!(timestamp(" 1:23:45 "), Some(5025000));
        assert_eq!(timestamp("83:45"), Some(5025000));
        assert_eq!(timestamp("5025"), Some(5025000));
        for s in [
            "",
            ":01",
            "-1",
            "1:60",
            "0:00:60",
            "1:2:3:4",
            "999999999999",
        ] {
            assert_eq!(timestamp(s), None)
        }
    }
    #[test]
    fn indexed_replay_tracks_elapsed_time_seek_pause_and_end() {
        let mut b = Builder::new().unwrap();
        for line in [
            "[00:00:10] Bob: late",
            "[00:00:02] Rae: first",
            "[00:00:02] Jay: next: yes",
            "[00:00:03] Rae: three",
        ] {
            b.push(text_row(line)).unwrap();
        }
        let mut room = Room::with_channels(
            Site::Twitch,
            "VOD Replay".into(),
            sync_channel(1).0,
            sync_channel(1).1,
        );
        room.limit = 2;
        room.replay = Some(Replay {
            archive: Some(b.finish().unwrap()),
            ..Default::default()
        });
        let now = Instant::now();
        room.seek_replay(1000, true, now).unwrap();
        assert!(room.lines.is_empty());
        room.poll_replay(now + Duration::from_millis(1001));
        assert_eq!(room.lines[0].name, "Rae");
        assert_eq!(room.lines[1].text, "next: yes");
        room.poll_replay(now + Duration::from_secs(3));
        assert_eq!(room.lines.len(), 2);
        assert_eq!(room.lines[1].text, "three");
        room.seek_replay(2000, false, now).unwrap();
        room.poll_replay(now + Duration::from_secs(100));
        assert_eq!(room.lines[0].text, "first");
        assert!(room.seek_replay(11000, true, now).is_err());
        room.seek_replay(8000, true, now).unwrap();
        room.poll_replay(now + Duration::from_secs(5));
        assert_eq!(room.lines.back().unwrap().text, "late");
        assert!(room.replay.as_ref().unwrap().running.is_none());
    }
    #[test]
    fn json_timestamp_and_emotes() {
        let sample = serde_json::json!({"comments":[{"content_offset_seconds":1.25,"commenter":{"display_name":"Ada"},"message":{"body":"Hi Kappa","user_color":"#123456","fragments":[{"text":"Kappa","emoticon":{"emoticon_id":"25"}}]}}]});
        let mut a = serde_json::from_slice::<Export>(&serde_json::to_vec(&sample).unwrap())
            .unwrap()
            .comments;
        let mut lines = VecDeque::new();
        assert_eq!(a.advance(1249, 10, &mut lines).unwrap(), 0);
        assert_eq!(a.advance(1250, 10, &mut lines).unwrap(), 1);
        assert_eq!(a.advance(1250, 10, &mut lines).unwrap(), 0);
        assert_eq!(lines[0].color, 0x123456);
        assert!(lines[0].icons["Kappa"].contains("/25/"));
        assert!(serde_json::from_str::<Export>(r#"{"comments":[]}"#).is_err());
    }
}
