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
        let rows = room.visible();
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
            self.show_source(self.active, site);
            self.rooms[self.active].combined = combined;
            self.rooms[self.active].placeholder();
        }
        self.rooms[self.active].reply = Some(reply);
        self.notice.clear();
        self.selection = Selection::default();
        self.history.reset();
        offer(self.input, None);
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
