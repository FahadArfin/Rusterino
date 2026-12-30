use super::*;

pub(super) fn mention(word: &str) -> Option<&str> {
    let name = word
        .trim_start_matches(['(', '[', '{', '"', '\'', '“'])
        .strip_prefix('@')?
        .trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '·')))
    .then_some(name)
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!a.is_ascii() && a.to_lowercase() == b.to_lowercase())
}

pub(super) fn name_color(l: &Line) -> u32 {
    if l.color == 0 {
        // Preserve the previous color seed without showing the echo label.
        let seed = if l.local_echo { " · local" } else { "" };
        [0x79d7ff, 0xf3ad86, 0xd7a6ff, 0x70deb9, 0xfe94b9][l
            .name
            .bytes()
            .chain(seed.bytes())
            .map(usize::from)
            .sum::<usize>()
            % 5]
    } else {
        let [_, red, green, blue] = l.color.to_be_bytes();
        let brightness = (red as u32 * 3 + green as u32 * 6 + blue as u32) / 10;
        let lift = 145u32.saturating_sub(brightness) as u8;
        u32::from_be_bytes([
            0,
            red.saturating_add(lift),
            green.saturating_add(lift),
            blue.saturating_add(lift),
        ])
    }
}

// Use the same platform's recent senders, including paused history. No
// persistent user directory or network lookup is needed for a mention.
pub(super) fn mention_color(source: &Room, word: &str) -> Option<u32> {
    let target = mention(word)?;
    let matches = |handle: &str| {
        let handle = handle.trim_start_matches('@');
        handle.eq_ignore_ascii_case(target)
            || (!target.is_ascii()
                && handle
                    .chars()
                    .flat_map(char::to_lowercase)
                    .eq(target.chars().flat_map(char::to_lowercase)))
    };
    source
        .lines
        .iter()
        .rev()
        .chain(source.held.iter().rev())
        .find(|line| !line.name.is_empty() && (matches(&line.sender_login) || matches(&line.name)))
        .map(name_color)
}

pub(super) fn personal(line: &Line, login: &Login) -> bool {
    if login.token.is_empty() || login.name.is_empty() || line.name.is_empty() {
        return false;
    }
    same(&line.reply_login, &login.name)
        || line
            .text
            .split_whitespace()
            .filter_map(mention)
            .any(|name| same(name, &login.name))
}

pub(super) struct Reply {
    pub name: String,
    pub seq: u64,
    parent: Option<String>,
}
impl Reply {
    fn from_line(l: &Line, site: Site) -> Option<Self> {
        let name = if l.sender_login.is_empty() {
            &l.name
        } else {
            &l.sender_login
        };
        let name = name.trim_start_matches('@');
        if name.is_empty() || name.chars().any(char::is_control) || l.local_echo {
            return None;
        }
        let parent = (site != Site::YouTube && valid_parent(&l.id)).then(|| l.id.clone());
        Some(Self {
            name: name.into(),
            seq: l.seq,
            parent,
        })
    }
    pub(super) fn outgoing(&self, text: &str) -> Outgoing {
        let text = if self.parent.is_none()
            && !text
                .split_whitespace()
                .next()
                .and_then(mention)
                .is_some_and(|n| same(n, &self.name))
        {
            format!("@{} {text}", self.name)
        } else {
            text.into()
        };
        Outgoing {
            text,
            parent: self.parent.clone(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Action {
    Reply,
    Copy,
}
pub(super) struct Button {
    pub action: Action,
    pub seq: u64,
    pub x: i32,
    pub y: i32,
    pub radius: i32,
}
impl Button {
    pub(super) fn hit(&self, x: i32, y: i32) -> bool {
        (x - self.x).abs() <= self.radius && (y - self.y).abs() <= self.radius
    }
}
impl App {
    pub(super) unsafe fn step_reply(&mut self, older: bool) {
        let Some(room) = self.rooms.get(self.active) else {
            return;
        };
        let current = room.reply.as_ref().map(|r| r.seq);
        if !older && current.is_none() {
            return;
        }
        let rows = self
            .thread
            .as_ref()
            .map_or_else(|| room.visible(), |t| t.rows(room));
        let eligible = |line: &&&Line| {
            line.origin.unwrap_or(room.site) == room.site
                && Reply::from_line(line, room.site).is_some()
        };
        let next = if older {
            rows.iter()
                .rev()
                .filter(eligible)
                .find(|l| current.is_none_or(|id| l.seq < id))
        } else {
            rows.iter()
                .filter(eligible)
                .find(|l| current.is_some_and(|id| l.seq > id))
        };
        if let Some(l) = next {
            self.start_reply(l.seq)
        } else if !older {
            self.selection = Selection::default();
            self.cancel_reply();
        }
    }
    pub(super) unsafe fn start_reply(&mut self, seq: u64) {
        let Some(r) = self.rooms.get(self.active) else {
            return;
        };
        if r.reply.as_ref().is_some_and(|reply| reply.seq == seq) {
            self.selection = Selection::default();
            self.cancel_reply();
            return;
        }
        let Some(l) = r.visible().into_iter().find(|l| l.seq == seq) else {
            return;
        };
        let site = l.origin.unwrap_or(r.site);
        let Some(reply) = Reply::from_line(l, site) else {
            return;
        };
        if r.site != site {
            let combined = r.combined;
            let thread = self.thread.take();
            self.show_source(self.active, site);
            self.thread = thread;
            self.rooms[self.active].combined = combined;
            self.rooms[self.active].placeholder();
        }
        self.rooms[self.active].reply = Some(reply);
        self.notice.clear();
        self.selection = Selection::default();
        self.history.reset();
        clear_preview(self.input);
        SetFocus(self.input);
        let end = GetWindowTextLengthW(self.input);
        SendMessageW(self.input, 0xb1, end as usize, end as isize);
        self.update();
    }
    pub(super) unsafe fn cancel_reply(&mut self) -> bool {
        if self
            .rooms
            .get_mut(self.active)
            .and_then(|r| r.reply.take())
            .is_some()
        {
            SetFocus(self.input);
            self.update();
            return true;
        }
        false
    }
}
// Exercise actual hit testing, draft ownership, and routing without a network session.
pub(super) unsafe fn check(
    a: &mut App,
    events: &SyncSender<Event>,
    kick: &Receiver<Outgoing>,
    twitch: &Receiver<Outgoing>,
) {
    let id = "885196de-cb67-427a-baa8-82f9b0fcd05f";
    a.logins[1] = Login {
        name: "viewer".into(),
        token: "fixture".into(),
        ..Default::default()
    };
    let linked = &mut a.rooms[0].linked[0];
    linked.status = "Connected".into();
    for (name, text) in [
        ("Roat_", "@xQc How did that work?"),
        ("shivy", "@Viewer, did you see that play?"),
    ] {
        events
            .send(Event::Chat(Line {
                name: name.into(),
                text: text.into(),
                id: id.into(),
                ..Default::default()
            }))
            .unwrap();
    }
    linked.tick(false);
    a.zoom(18);
    set(a.input, "unsent");
    let dc = GetDC(a.hw);
    a.paint(dc, 640, 410);
    assert!(a.message_buttons.is_empty());
    let y = 410 - COMPOSER_HEIGHT - 5 - 16;
    let pick = |a: &mut App, y| {
        a.pointer = Some((120, y));
        a.paint(dc, 640, 410);
        assert!(a.message_buttons.is_empty());
        a.click(120, y);
        a.finish_selection(120, y);
        a.pointer = None;
        a.paint(dc, 640, 410);
        assert_eq!(a.message_buttons.len(), 2);
        let [reply, copy] = a.message_buttons.as_slice() else {
            unreachable!()
        };
        assert_eq!(reply.action, Action::Reply);
        assert_eq!(copy.action, Action::Copy);
        assert!(copy.hit(copy.x, y) && !reply.hit(copy.x, y));
        (reply.x, reply.seq)
    };
    let (_, ordinary) = pick(a, y - 33);
    a.pointer = Some((120, y));
    a.paint(dc, 640, 410);
    assert_eq!(a.message_buttons[0].seq, ordinary);
    assert!(a.key(27));
    let (x, mention) = pick(a, y);
    assert_ne!(ordinary, mention);
    assert_eq!(a.selection.text, "@Viewer, did you see that play?");
    a.click(x, y);
    assert_eq!(a.rooms[0].site, Site::Kick);
    assert!(a.rooms[0].combined);
    assert_eq!(read(a.input), "kick draft");
    assert_eq!(a.rooms[0].reply.as_ref().unwrap().name, "shivy");
    pick(a, y);
    a.click(x, y);
    assert!(a.rooms[0].reply.is_none());
    pick(a, y);
    a.click(x, y);
    assert!(a.key(27));
    assert!(a.rooms[0].reply.is_none());
    assert_eq!(read(a.input), "kick draft");
    pick(a, y);
    a.click(x, y);
    a.paint(dc, 640, 410);
    assert!(a.message_buttons.is_empty());
    assert!(a.rooms[0].reply.is_some());
    a.send(false);
    let reply = kick.try_recv().unwrap();
    assert_eq!(reply.parent.as_deref(), Some(id));
    assert_eq!(reply.text, "kick draft");
    assert!(a.rooms[0].reply.is_none());
    assert!(twitch.try_recv().is_err());
    a.show_source(0, Site::Twitch);
    assert_eq!(read(a.input), "unsent");
    ReleaseDC(a.hw, dc);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outgoing_echo_keeps_the_plain_username_and_is_not_a_reply_target() {
        let line = Line::outgoing_echo("viewer", "hello".into());
        assert_eq!(line.name, "viewer");
        assert_eq!(line.text, "hello");
        assert!(line.live.is_none());
        assert!(Reply::from_line(&line, Site::Twitch).is_none());
        assert_eq!(
            Range(Point(0, 0), Point(0, usize::MAX)).text([&line]),
            "viewer: hello"
        );
    }
    #[test]
    fn mentions_use_the_latest_matching_sender_color_in_their_own_chat() {
        let room =
            |site| Room::with_channels(site, "demo".into(), sync_channel(1).0, sync_channel(1).1);
        let mut chat = room(Site::Twitch);
        let mut other = room(Site::Kick);
        let user = Line {
            name: "Lewwy".into(),
            sender_login: "lew_login".into(),
            color: 0xff0080,
            ..Default::default()
        };
        chat.held.push_back(Line {
            name: user.name.clone(),
            color: 0xff0000,
            ..Default::default()
        });
        assert_eq!(
            mention_color(&chat, "@lewwy"),
            Some(name_color(&chat.held[0]))
        );
        let expected = name_color(&user);
        assert_ne!(expected, user.color);
        chat.lines.push_back(user);
        for word in ["@Lewwy", "@LEWWY,", "(@lew_login)!"] {
            assert_eq!(mention_color(&chat, word), Some(expected));
        }
        for word in ["@Lewwy2", "@lew", "Lewwy", "a@Lewwy"] {
            assert_eq!(mention_color(&chat, word), None);
        }
        let user = Line {
            name: "@Lewwy".into(),
            ..Default::default()
        };
        let fallback = name_color(&user);
        other.lines.push_back(user);
        chat.linked.push(other);
        assert_eq!(mention_color(&chat, "@Lewwy"), Some(expected));
        assert_eq!(
            mention_color(chat.source(Site::Kick).unwrap(), "@Lewwy"),
            Some(fallback)
        );
    }
    #[test]
    fn personal_tags_require_an_exact_account() {
        let mut l = Line {
            name: "sender".into(),
            ..Default::default()
        };
        let mut login = Login {
            name: "Me_1".into(),
            token: "test".into(),
            ..Default::default()
        };
        for text in ["@me_1!", "hello (@Me_1),", "@Me_1:", "@other @ME_1"] {
            l.text = text.into();
            assert!(personal(&l, &login));
        }
        for text in [
            "me_1",
            "@me_12",
            "@me_1.other",
            "user@me_1",
            "@",
            "@streamer",
        ] {
            l.text = text.into();
            assert!(!personal(&l, &login));
        }
        l.reply_login = "me_1".into();
        assert!(personal(&l, &login));
        login.token.clear();
        assert!(!personal(&l, &login));
    }
    #[test]
    fn reply_uses_parent_or_one_mention() {
        let l = Line {
            name: "@viewer".into(),
            id: "885196de-cb67-427a-baa8-82f9b0fcd05f".into(),
            ..Default::default()
        };
        for site in [Site::Twitch, Site::Kick] {
            let out = Reply::from_line(&l, site).unwrap().outgoing("hi");
            assert_eq!(out.text, "hi");
            assert_eq!(out.parent.as_ref(), Some(&l.id));
        }
        let reply = Reply::from_line(&l, Site::YouTube).unwrap();
        assert_eq!(reply.outgoing("hi").text, "@viewer hi");
        assert_eq!(reply.outgoing("@viewer hi").text, "@viewer hi");
        assert!(reply.outgoing("hi").parent.is_none());
    }
}

pub(super) struct Context {
    pub thread_button: bool,
    pub seq: u64,
    pub top: i32,
    pub height: i32,
}

impl Context {
    pub(super) fn hit(&self, x: i32, y: i32) -> bool {
        x >= 12 && (self.top..self.top + self.height).contains(&y)
    }

    pub(super) unsafe fn draw(&self, dc: HDC, w: i32, line: &Line, source: &Room, hot: bool) {
        let Some(parent) = &line.parent else { return };
        let y = self.top;
        let h = self.height;
        let muted = if hot { WHITE } else { 0x999ba6 };
        if hot {
            rect(dc, 10, y, w - 20, h, 0x20222a);
        }
        let w = if self.thread_button {
            label(dc, w - 80, y, 68, h, "Thread", 0x93bfff, true);
            w - 74
        } else {
            w
        };
        glyph::reply(dc, 23, y + h / 2, 8, muted);
        let handle = if line.reply_login.is_empty() {
            "original message".into()
        } else {
            format!("@{}", line.reply_login)
        };
        let color = mention_color(source, &handle).unwrap_or(0xa7bfff);
        let mut x = 38;
        for (part, ink) in [
            ("Replying to ", muted),
            (handle.as_str(), color),
            (if parent.snippet.is_empty() { "" } else { ": " }, muted),
            (parent.snippet.as_str(), 0xc0c2cc),
        ] {
            if x >= w - 14 {
                break;
            }
            let text = wide(part);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
            label(dc, x, y, w - x - 14, h, part, ink, false);
            x += size.cx;
        }
    }
}

#[cfg(test)]
#[test]
fn timeout_preserves_only_earlier_messages_and_reply_jump_uses_exact_id() {
    let (tx, rx) = sync_channel(16);
    let mut room = Room::with_channels(Site::Twitch, "test".into(), sync_channel(1).0, rx);
    let send = |id: &str, user: &str| {
        tx.send(Event::Chat(Line {
            id: id.into(),
            name: "Viewer".into(),
            initial_user: Some(user.into()),
            text: id.into(),
            ..Default::default()
        }))
        .unwrap();
    };
    send("first", "1");
    send("second", "1");
    send("other", "2");
    room.tick(false);
    room.scroll_by(1, Instant::now());
    send("third", "1");
    tx.send(Event::Timeout {
        login: "viewer".into(),
        user_id: "1".into(),
    })
    .unwrap();
    send("later", "1");
    tx.send(Event::Chat(Line {
        name: "another".into(),
        parent: Some(Box::new(crate::chat::Parent {
            id: "first".into(),
            snippet: String::new(),
        })),
        ..Default::default()
    }))
    .unwrap();
    room.tick(false);
    let lines = room.visible();
    assert_eq!(
        lines.iter().map(|l| l.timed_out).collect::<Vec<_>>(),
        [true, true, false, true, false, false]
    );
    let (first, reply) = (lines[0].seq, lines[5].seq);
    assert!(room.jump_to_parent(reply));
    assert_eq!(room.scroll.target, Some(first));
    assert_eq!(room.scroll.offset, 5.);
    tx.send(Event::Remove("first".into())).unwrap();
    room.tick(false);
    assert!(!room.jump_to_parent(reply));
    assert!(room.lines.back().unwrap().parent.is_none());
    tx.send(Event::Clear {
        login: "viewer".into(),
        user_id: "1".into(),
    })
    .unwrap();
    room.tick(false);
    assert_eq!(room.visible_len(), 2);
}

pub(super) unsafe fn check_context(a: &mut App) {
    let (tx, rx) = sync_channel(8);
    let mut room = Room::with_channels(Site::Twitch, "demo".into(), sync_channel(1).0, rx);
    let id = "885196de-cb67-427a-baa8-82f9b0fcd05f";
    let line = |tags: &str, name: &str, text: &str| {
        tx.send(Event::Chat(crate::chat::parse_line(tags, name, text)))
            .unwrap();
    };
    line(
        &format!("id={id};color=#ff5050"),
        "Mira",
        "Did you see that last play?",
    );
    line("color=#56d1ff", "Sky", "That was close!");
    line(
        &format!("reply-parent-msg-id={id};reply-parent-user-login=Mira;color=#ffcd62"),
        "Luna",
        "@Mira I caught the replay!",
    );
    line("user-id=11", "Echo", "Check out this clip");
    tx.send(Event::Timeout {
        login: "echo".into(),
        user_id: "11".into(),
    })
    .unwrap();
    tx.send(Event::Chat(Line::note("Echo has been timed out for 15s.")))
        .unwrap();
    room.tick(false);
    let original = room.lines[0].seq;
    a.rooms = vec![room];
    a.select(0);
    a.zoom(18);
    let dc = GetDC(a.hw);
    a.paint(dc, 640, 340);
    let top = a.contexts[0].top;
    a.click(a.width() - 40, top + 10);
    assert_eq!(a.thread.as_ref().unwrap().rows(&a.rooms[0]).len(), 2);
    line(
        &format!("reply-parent-msg-id={id};reply-parent-user-login=Mira;color=#56d1ff"),
        "Sky",
        "@Mira The timing was perfect.",
    );
    line(
        &format!(
            "reply-parent-msg-id=10000000-cb67-427a-baa8-82f9b0fcd05f;reply-thread-parent-msg-id={id};reply-parent-user-login=Luna;reply-parent-msg-body=I\\scaught\\sthe\\sreplay!;color=#9ef198"
        ),
        "Jay",
        "@Luna Can you share the clip?",
    );
    a.rooms[0].tick(false);
    a.paint(dc, 640, 340);
    assert_eq!(a.thread.as_ref().unwrap().rows(&a.rooms[0]).len(), 4);
    assert_eq!(a.contexts.len(), 1);
    a.paint(dc, 480, 270);
    a.scroll(-1);
    assert!(a.thread.as_ref().unwrap().scroll > 0);
    assert!(a.key(27));
    assert!(a.thread.is_none());
    a.paint(dc, 640, 460);
    let top = a.contexts.last().unwrap().top;
    a.click(80, top + 10);
    assert_eq!(a.rooms[0].scroll.target, Some(original));
    a.paint(dc, 640, 340);
    assert!(a.selection.spans.iter().any(|s| s.point.0 == original));
    assert!(a.rooms[0].scroll.paused());
    let paused = a.rooms[0].scroll.offset;
    a.open_thread(original);
    a.paint(dc, 640, 340);
    assert!(a.thread.is_some());
    a.click(18, chrome::HEIGHT + 20);
    assert!(a.thread.is_none());
    assert_eq!(a.rooms[0].scroll.offset, paused);
    ReleaseDC(a.hw, dc);
}
