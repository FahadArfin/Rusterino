use super::*;

pub(super) const TOP: i32 = chrome::HEIGHT + 44;

// Hold only the Twitch thread key. Re-read the channel's bounded history so
// incoming replies, moderation and buffer eviction are reflected immediately.
pub(super) struct View {
    root: String,
    pub scroll: i32,
    pub more: bool,
}

impl View {
    pub fn new(room: &Room, seq: u64) -> Option<Self> {
        let rows = room.visible();
        let line = rows
            .iter()
            .find(|l| l.seq == seq && l.origin == Some(Site::Twitch))?;
        let root = line.thread_root.as_deref().unwrap_or(&line.id);
        if root.is_empty()
            || !rows
                .iter()
                .any(|l| l.origin == Some(Site::Twitch) && l.thread_root.as_deref() == Some(root))
        {
            return None;
        }
        Some(Self {
            root: root.to_owned(),
            scroll: 0,
            more: false,
        })
    }

    pub fn original(&self, line: &Line) -> bool {
        line.id == self.root
    }

    pub fn direct(&self, line: &Line) -> bool {
        line.parent.as_ref().is_some_and(|p| p.id == self.root)
    }

    pub fn rows<'a>(&self, room: &'a Room) -> Vec<&'a Line> {
        self.filter(room.visible())
    }
    pub fn filter<'a>(&self, mut rows: Vec<&'a Line>) -> Vec<&'a Line> {
        rows.retain(|l| {
            l.origin == Some(Site::Twitch)
                && (self.original(l) || l.thread_root.as_deref() == Some(self.root.as_str()))
        });
        rows
    }

    pub unsafe fn header(&self, dc: HDC, w: i32, rows: &[&Line]) {
        let y = chrome::HEIGHT;
        rect(dc, 0, y, w, TOP - y, 0x18191f);
        glyph::reply(dc, 23, y + 22, 9, 0x93bfff);
        label(dc, 42, y, 65, 44, "Thread", WHITE, false);
        let original = rows.iter().find(|l| self.original(l));
        let count = rows.len() - usize::from(original.is_some());
        let noun = if count == 1 { "reply" } else { "replies" };
        let info = match original {
            Some(l) => format!("{count} {noun} to @{}", l.name),
            None => format!("{count} {noun}   ·   Original unavailable"),
        };
        label(dc, 111, y, w - 166, 44, &info, MUTED, false);
        glyph::close(dc, w - 23, y + 22, 7, WHITE);
        rect(dc, 0, TOP - 1, w, 1, 0x363740);
    }
}

impl App {
    pub(super) unsafe fn open_thread(&mut self, seq: u64) {
        if let Some(view) = self.rooms.get(self.active).and_then(|r| View::new(r, seq)) {
            self.set_thread(Some(view));
        } else {
            self.say("Thread no longer in chat history");
        }
    }

    pub(super) unsafe fn set_thread(&mut self, view: Option<View>) {
        self.thread = view;
        self.selection = Selection::default();
        self.message_buttons.clear();
        self.contexts.clear();
        self.notice.clear();
        self.hover_since = None;
        self.update();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = "10000000-cb67-427a-baa8-82f9b0fcd05f";
    const CHILD: &str = "20000000-cb67-427a-baa8-82f9b0fcd05f";

    #[test]
    fn thread_is_scoped_live_and_moderated() {
        let (tx, rx) = sync_channel(12);
        let mut room = Room::with_channels(Site::Twitch, "chat".into(), sync_channel(1).0, rx);
        let send = |tags: &str, text: &str| {
            tx.send(Event::Chat(crate::chat::parse_line(tags, "viewer", text)))
                .unwrap();
        };
        send(&format!("id={ROOT}"), "root");
        send("", "@viewer plain mention");
        send(&format!("id={CHILD};reply-parent-msg-id={ROOT}"), "direct");
        room.tick(false);
        let original = room.lines[0].seq;
        let view = View::new(&room, original).unwrap();
        assert!(View::new(&room, room.lines[1].seq).is_none());
        room.scroll_by(1, Instant::now());
        send(&format!("reply-parent-msg-id={CHILD}"), "nested");
        room.tick(false);
        let nested = View::new(&room, room.lines[0].seq).unwrap();
        assert_eq!(nested.root, ROOT);
        assert_eq!(view.rows(&room).len(), 3);
        tx.send(Event::Remove(CHILD.into())).unwrap();
        send(
            &format!("reply-parent-msg-id={CHILD};reply-thread-parent-msg-id={ROOT}"),
            "another",
        );
        room.tick(false);
        let mut kick = Room::with_channels(
            Site::Kick,
            "chat".into(),
            sync_channel(1).0,
            sync_channel(1).1,
        );
        kick.lines.push_back(Line {
            id: ROOT.into(),
            origin: Some(Site::Kick),
            ..Default::default()
        });
        room.linked.push(kick);
        room.combined = true;
        assert_eq!(
            view.rows(&room)
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>(),
            ["root", "nested", "another"]
        );
        tx.send(Event::Remove(ROOT.into())).unwrap();
        room.tick(false);
        assert_eq!(view.rows(&room).len(), 2);
        assert!(room.scroll.paused());
    }
}
