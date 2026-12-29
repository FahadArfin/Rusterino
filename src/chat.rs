use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        LazyLock,
        mpsc::{Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, stream::MaybeTlsStream};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
pub type Result<T> = std::result::Result<T, &'static str>;
pub static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into()
});
pub fn get(url: &str) -> Result<Value> {
    HTTP.get(url)
        .call()
        .map_err(|_| "Request failed")?
        .body_mut()
        .read_json()
        .map_err(|_| "Invalid response")
}
pub fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Site {
    Twitch,
    Kick,
    YouTube,
}
use Site::*;
pub const SITES: [Site; 3] = [Twitch, Kick, YouTube];
impl Site {
    pub fn parse(self, input: &str) -> Option<String> {
        let raw = input.trim().trim_start_matches('#');
        let mut name = raw.to_owned();
        if raw.contains('/') {
            let u = url::Url::parse(raw)
                .or_else(|_| url::Url::parse(&format!("https://{raw}")))
                .ok()?;
            let host = u.host_str()?.trim_start_matches("www.");
            let mut path = u.path_segments()?;
            let first = path.next()?;
            name = match (self, host, first) {
                (Twitch, "twitch.tv", v) | (Kick, "kick.com", v) | (YouTube, "youtu.be", v) => {
                    v.into()
                }
                (YouTube, "youtube.com" | "m.youtube.com", "live" | "embed") => path.next()?.into(),
                (YouTube, "youtube.com" | "m.youtube.com", "watch" | "live_chat") => {
                    u.query_pairs().find(|(k, _)| k == "v")?.1.into_owned()
                }
                _ => return None,
            };
        }
        if self != YouTube {
            name.make_ascii_lowercase()
        }
        (!name.is_empty()
            && name.len() <= 50
            && (self != YouTube || name.len() == 11)
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || (self != Twitch && b == b'-')))
        .then_some(name)
    }
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Login {
    pub token: String,
    pub name: String,
    pub refresh: String,
    pub expires: u64,
    pub client: String,
}
pub struct Parent {
    pub id: String,
    pub snippet: String,
}

#[derive(Default)]
pub struct Line {
    pub parent: Option<Box<Parent>>,
    pub thread_root: Option<Box<str>>,
    pub timed_out: bool,
    pub origin: Option<Site>,
    pub reply_login: String,
    pub sender_login: String,
    // Initial polling results have no live timestamp but still need a stable identity.
    pub initial_user: Option<Box<str>>,
    pub author_image: Option<Box<str>>,
    pub sub_months: u16,
    pub moderator: bool,
    pub subscriber: bool,
    pub badges: Box<str>,
    pub local_echo: bool,
    pub collapsed: bool,
    // Only newly received viewer messages participate in live suggestions.
    pub live: Option<(Instant, String)>,
    pub seq: u64,
    pub name: String,
    pub text: String,
    pub color: u32,
    pub icons: HashMap<String, String>,
    pub id: String,
}
impl Line {
    pub fn outgoing_echo(name: &str, text: String) -> Self {
        Self {
            name: name.into(),
            text,
            local_echo: true,
            ..Default::default()
        }
    }

    pub fn from_sender(&self, login: &str, user_id: &str) -> bool {
        if !user_id.is_empty() && !self.author_id().is_empty() {
            return self.author_id() == user_id;
        }
        let handle = if self.sender_login.is_empty() {
            &self.name
        } else {
            &self.sender_login
        };
        !login.is_empty() && handle.eq_ignore_ascii_case(login)
    }

    pub fn author_id(&self) -> &str {
        self.live
            .as_ref()
            .map(|(_, id)| id.as_str())
            .or(self.initial_user.as_deref())
            .unwrap_or("")
    }
    pub fn note(t: &str) -> Self {
        Self {
            text: t.into(),
            ..Default::default()
        }
    }
}
pub enum Event {
    Chat(Line),
    Status(String),
    Emotes(Vec<crate::catalog::Entry>),
    Badges(crate::badges::Update),
    Remove(String),
    Clear { login: String, user_id: String },
    Timeout { login: String, user_id: String },
}
#[derive(Debug)]
pub struct Outgoing {
    pub text: String,
    pub parent: Option<String>,
}
impl Outgoing {
    fn twitch(&self, room: &str) -> String {
        let prefix = self
            .parent
            .as_deref()
            .filter(|id| valid_parent(id))
            .map(|id| format!("@reply-parent-msg-id={id} "))
            .unwrap_or_default();
        format!("{prefix}PRIVMSG #{room} :{}", self.text)
    }
    fn kick(&self, owner: u64) -> Value {
        let mut body = json!({"broadcaster_user_id":owner,"content":self.text,"type":"user"});
        if let Some(id) = self.parent.as_deref().filter(|id| valid_parent(id)) {
            body["reply_to_message_id"] = json!(id);
        }
        body
    }
}
pub fn valid_parent(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub struct Session {
    pub site: Site,
    pub room: String,
    pub login: Login,
    pub tx: SyncSender<Event>,
    pub rx: Receiver<Outgoing>,
}
impl Session {
    fn emit(&self, e: Event) -> Result<()> {
        self.tx.send(e).map_err(|_| "Closed")
    }
    fn status(&self, msg: &str) -> Result<()> {
        self.emit(Event::Status(msg.into()))
    }
    fn outgoing(&self) -> Result<Option<Outgoing>> {
        match self.rx.try_recv() {
            Ok(t) if !t.text.is_empty() && !t.text.contains(['\r', '\n', '\0']) => Ok(Some(t)),
            Ok(_) | Err(TryRecvError::Empty) => Ok(None),
            Err(_) => Err("Closed"),
        }
    }
    pub fn run(self) {
        if self.site == Kick {
            let name = self.room.clone();
            let tx = self.tx.clone();
            thread::spawn(move || crate::kick_emotes::catalog(&name, tx));
        }
        let mut backoff = 2;
        loop {
            let start = Instant::now();
            let result = match self.site {
                Twitch => self.twitch(),
                Kick => self.kick(),
                YouTube => self.youtube(),
            };
            if let Err(e) = result {
                if e == "Closed" || self.status(e).is_err() {
                    break;
                }
                if e.contains("Setup") || e.contains("ended") || e.contains("Sign in") {
                    break;
                }
            }
            if start.elapsed().as_secs() > 45 {
                backoff = 2
            }
            match self.rx.recv_timeout(Duration::from_secs(backoff)) {
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(_) => {
                    let _ = self.emit(Event::Chat(Line::note(
                        "Disconnected. Message was not sent.",
                    )));
                }
                _ => {}
            }
            backoff = (backoff * 2).min(60);
        }
    }
    fn twitch(&self) -> Result<()> {
        self.status("Connecting…")?;
        let (mut ws, _) = tungstenite::connect("wss://irc-ws.chat.twitch.tv:443")
            .map_err(|_| "Twitch connection failed • retrying")?;
        if let MaybeTlsStream::NativeTls(t) = ws.get_mut() {
            t.get_ref()
                .set_read_timeout(Some(Duration::from_millis(250)))
                .ok();
            t.get_ref()
                .set_write_timeout(Some(Duration::from_secs(8)))
                .ok();
        }
        let err = "Disconnected • reconnecting";
        let mut send = |line: String| ws.send(Message::text(line)).map_err(|_| err);
        send("CAP REQ :twitch.tv/tags twitch.tv/commands".into())?;
        if self.login.token.is_empty() {
            send("NICK justinfan456872".into())?
        } else {
            send(format!("PASS oauth:{}", self.login.token))?;
            send(format!("NICK {}", self.login.name))?
        }
        send(format!("JOIN #{}", self.room))?;
        let mut loaded = false;
        let mut my_badges = String::new();
        let mut my_id = String::new();
        let mut _listener = None;
        let mut seen = Instant::now();
        let mut validated = Instant::now();
        loop {
            if validated.elapsed().as_secs() >= 3500 && !self.login.token.is_empty() {
                crate::auth::validate(&self.login.token)?;
                validated = Instant::now()
            }
            if seen.elapsed().as_secs() > 390 || (!loaded && seen.elapsed().as_secs() > 30) {
                return Err(err);
            }
            if let Some(msg) = self.outgoing()? {
                if !self.login.token.is_empty() {
                    ws.send(Message::text(msg.twitch(&self.room)))
                        .map_err(|_| "Send failed • reconnecting")?;
                    let mut line = Line::outgoing_echo(&self.login.name, msg.text);
                    if let Some(id) = msg.parent.filter(|id| valid_parent(id)) {
                        line.parent = Some(Box::new(Parent {
                            id,
                            snippet: String::new(),
                        }));
                    }
                    line.badges = my_badges.as_str().into();
                    if !my_id.is_empty() {
                        line.initial_user = Some(my_id.as_str().into());
                    }
                    self.emit(Event::Chat(line))?;
                }
            }
            let frame = match ws.read() {
                Ok(f) => f,
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                _ => return Err(err),
            };
            seen = Instant::now();
            if frame.is_close() {
                return Err(err);
            }
            if !frame.is_text() {
                continue;
            }
            for raw in frame.to_text().unwrap_or("").lines() {
                if raw.starts_with("PING") {
                    ws.send(Message::text(raw.replacen("PING", "PONG", 1)))
                        .map_err(|_| err)?;
                    continue;
                }
                let (tags, rest) = raw
                    .strip_prefix('@')
                    .and_then(|x| x.split_once(' '))
                    .unwrap_or(("", raw));
                let mut fields = rest.split_whitespace();
                let prefix = fields.next().unwrap_or_default();
                let cmd = fields.next().unwrap_or_default();
                let body = rest.split_once(" :").map(|p| p.1).unwrap_or_default();
                match cmd {
                    "GLOBALUSERSTATE" => my_id = tag(tags, "user-id").to_owned(),
                    "USERSTATE" => my_badges = tag(tags, "badges").to_owned(),
                    "ROOMSTATE" | "PRIVMSG" if !loaded => {
                        loaded = true;
                        self.status("Connected")?;
                        let id = tag(tags, "room-id").to_owned();
                        if id.parse::<u64>().is_ok() {
                            _listener = Some(crate::badges::listen(id.clone(), self.tx.clone()));
                        }
                        let tx = self.tx.clone();
                        let login = self.login.clone();
                        thread::spawn(move || crate::emotes::catalog(&id, tx, login));
                    }
                    "RECONNECT" => return Err(err),
                    "NOTICE" => {
                        self.emit(Event::Chat(Line::note(body)))?;
                        if body.contains("authentication failed") {
                            return Err("Sign in again");
                        }
                    }
                    "CLEARMSG" => self.emit(Event::Remove(tag(tags, "target-msg-id").into()))?,
                    "CLEARCHAT" => {
                        self.emit(moderation_event(tags, body))?;
                        if let Some(text) = moderation_notice(tags, body) {
                            self.emit(Event::Chat(Line::note(&text)))?;
                        }
                    }
                    _ => {}
                }
                if cmd == "PRIVMSG" {
                    self.emit(Event::Chat(parse_line(tags, prefix, body)))?
                }
            }
        }
    }
    fn kick(&self) -> Result<()> {
        let info = get(&format!("https://kick.com/api/v2/channels/{}", self.room))?;
        let id = info["id"].as_u64().ok_or("Kick channel unavailable")?;
        let owner = info["user_id"].as_u64().unwrap_or(0);
        drop(info);
        let mut recent = VecDeque::<String>::new();
        let mut initial = true;
        loop {
            let v = get(&format!("https://kick.com/api/v2/channels/{id}/messages"))?;
            let list = v["data"]["messages"]
                .as_array()
                .ok_or("Kick feed unavailable")?;
            self.status("Recent chat • polling")?;
            for m in list.iter().rev() {
                let key = s(&m["id"]).to_owned();
                if key.is_empty() || recent.contains(&key) {
                    continue;
                }
                recent.push_back(key.clone());
                if recent.len() > 200 {
                    recent.pop_front();
                }
                let uid = m["sender"]["id"]
                    .as_u64()
                    .map(|id| id.to_string())
                    .unwrap_or_default();
                let live = !initial && s(&m["type"]) == "message";
                let mut line = Line {
                    initial_user: (!live).then(|| uid.as_str().into()),
                    live: live.then(|| (Instant::now(), uid)),
                    name: s(&m["sender"]["username"]).into(),
                    id: key,
                    color: color(s(&m["sender"]["identity"]["color"])),
                    ..Default::default()
                };
                for (i, part) in s(&m["content"]).split("[emote:").enumerate() {
                    if i > 0
                        && let Some((em, tail)) = part.split_once(']')
                        && let Some((id, name)) = em.split_once(':')
                        && id.parse::<u64>().is_ok()
                    {
                        line.icons.insert(
                            name.into(),
                            format!("https://files.kick.com/emotes/{id}/fullsize"),
                        );
                        line.text.push_str(&format!(" {name} {tail}"));
                        continue;
                    }
                    line.text.push_str(part);
                }
                self.emit(Event::Chat(line))?;
            }
            initial = false;
            self.wait(3000, |t| {
                self.post("https://api.kick.com/public/v1/chat", t.kick(owner))
            })?;
        }
    }
    fn post(&self, url: &str, body: Value) -> bool {
        !self.login.token.is_empty()
            && HTTP
                .post(url)
                .header("Authorization", format!("Bearer {}", self.login.token))
                .send_json(body)
                .is_ok()
    }
    fn wait(&self, ms: u64, mut post: impl FnMut(Outgoing) -> bool) -> Result<()> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            match self
                .rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(t) => {
                    if !post(t) {
                        self.emit(Event::Chat(Line::note(
                            "Message failed. Check sign-in and channel permissions.",
                        )))?
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("Closed"),
                _ => break,
            }
        }
        Ok(())
    }
    fn youtube(&self) -> Result<()> {
        let key = crate::auth::setting("YOUTUBE_API_KEY");
        let api = |path: &str, params: &[(&str, &str)]| -> Result<Value> {
            let mut req = HTTP.get(format!("https://youtube.googleapis.com/youtube/v3/{path}"));
            if !self.login.token.is_empty() {
                req = req.header("Authorization", format!("Bearer {}", self.login.token));
            } else if !key.is_empty() {
                req = req.header("X-Goog-Api-Key", &key)
            } else {
                return Err("Setup required • Accounts → API settings");
            }
            for (k, v) in params {
                req = req.query(*k, *v);
            }
            req.call()
                .map_err(|_| "YouTube request failed • check quota or login")?
                .body_mut()
                .read_json()
                .map_err(|_| "Invalid YouTube response")
        };
        let v = api(
            "videos",
            &[("part", "liveStreamingDetails"), ("id", &self.room)],
        )?;
        let id = v["items"][0]["liveStreamingDetails"]["activeLiveChatId"]
            .as_str()
            .ok_or("Live chat unavailable or ended")?;
        let mut page = String::new();
        loop {
            let mut args = vec![("part", "snippet,authorDetails"), ("liveChatId", id)];
            if !page.is_empty() {
                args.push(("pageToken", &page))
            }
            let data = api("liveChat/messages", &args)?;
            self.status("Connected • YouTube API")?;
            for m in data["items"].as_array().into_iter().flatten() {
                if let Some(t) = m["snippet"]["displayMessage"].as_str() {
                    let author = &m["authorDetails"];
                    let uid = s(&author["channelId"]);
                    let live = !page.is_empty() && s(&m["snippet"]["type"]) == "textMessageEvent";
                    self.emit(Event::Chat(Line {
                        initial_user: (!live).then(|| uid.into()),
                        live: live.then(|| (Instant::now(), uid.into())),
                        author_image: author["profileImageUrl"].as_str().map(Into::into),
                        moderator: author["isChatModerator"].as_bool().unwrap_or(false),
                        subscriber: author["isChatSponsor"].as_bool().unwrap_or(false),
                        name: s(&m["authorDetails"]["displayName"]).into(),
                        text: t.into(),
                        id: s(&m["id"]).into(),
                        ..Default::default()
                    }))?
                }
            }
            page = data["nextPageToken"]
                .as_str()
                .ok_or("Broadcast ended")?
                .into();
            self.wait(data["pollingIntervalMillis"].as_u64().unwrap_or(5000).max(5000),|t|self.post("https://youtube.googleapis.com/youtube/v3/liveChat/messages?part=snippet",json!({"snippet":{"liveChatId":id,"type":"textMessageEvent","textMessageDetails":{"messageText":t.text}}})))?;
        }
    }
}
fn tag<'a>(tags: &'a str, k: &str) -> &'a str {
    tags.split(';')
        .filter_map(|x| x.split_once('='))
        .find(|p| p.0 == k)
        .map(|p| p.1)
        .unwrap_or("")
}
fn moderation_event(tags: &str, body: &str) -> Event {
    let login = body.to_owned();
    let user_id = tag(tags, "target-user-id").to_owned();
    if !(login.is_empty() && user_id.is_empty())
        && tag(tags, "ban-duration")
            .parse::<u64>()
            .is_ok_and(|t| t > 0)
    {
        Event::Timeout { login, user_id }
    } else {
        Event::Clear { login, user_id }
    }
}

fn moderation_notice(tags: &str, login: &str) -> Option<String> {
    if login.is_empty() {
        return None;
    }
    let duration = tag(tags, "ban-duration");
    if duration.is_empty() {
        return Some(format!("{login} has been banned."));
    }
    let seconds = duration.parse::<u64>().ok()?;
    let mut parts = Vec::new();
    for (n, unit) in [
        (seconds / 86400, "d"),
        (seconds / 3600 % 24, "h"),
        (seconds / 60 % 60, "m"),
        (seconds % 60, "s"),
    ] {
        if n > 0 {
            parts.push(format!("{n}{unit}"));
        }
    }
    (!parts.is_empty()).then(|| format!("{login} has been timed out for {}.", parts.join(" ")))
}
#[test]
fn twitch_moderation_notices() {
    assert_eq!(
        moderation_notice("ban-duration=15;target-user-id=1", "viewer").unwrap(),
        "viewer has been timed out for 15s."
    );
    assert_eq!(
        moderation_notice("ban-duration=3660", "viewer").unwrap(),
        "viewer has been timed out for 1h 1m."
    );
    assert_eq!(
        moderation_notice("target-user-id=1", "viewer").unwrap(),
        "viewer has been banned."
    );
    assert!(moderation_notice("room-id=2", "").is_none());
}
fn color(c: &str) -> u32 {
    u32::from_str_radix(c.trim_start_matches('#'), 16).unwrap_or(0)
}
pub(crate) fn parse_line(tags: &str, prefix: &str, text: &str) -> Line {
    let mut name = tag(tags, "display-name").to_string();
    if name.is_empty() {
        name = prefix
            .trim_start_matches(':')
            .split('!')
            .next()
            .unwrap_or("")
            .into()
    }
    let mut l = Line {
        sender_login: prefix
            .trim_start_matches(':')
            .split('!')
            .next()
            .unwrap_or_default()
            .into(),
        reply_login: tag(tags, "reply-parent-user-login").into(),
        badges: tag(tags, "badges").into(),
        moderator: tag(tags, "mod") == "1",
        subscriber: tag(tags, "subscriber") == "1",
        sub_months: tag(tags, "badge-info")
            .split(',')
            .find_map(|b| b.strip_prefix("subscriber/")?.parse().ok())
            .unwrap_or(0),
        live: Some((Instant::now(), tag(tags, "user-id").into())),
        name,
        text: text.to_owned(),
        color: color(tag(tags, "color")),
        id: tag(tags, "id").into(),
        ..Default::default()
    };
    for group in tag(tags, "emotes").split('/') {
        if let Some((id, ranges)) = group.split_once(':')
            && let Some((a, b)) = ranges.split(',').next().and_then(|r| r.split_once('-'))
            && let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>())
            && start <= end
            && end < 4096
        {
            let word: String = text.chars().skip(start).take(end - start + 1).collect();
            l.icons.insert(
                word,
                format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/1.0"),
            );
        }
    }
    let parent_id = tag(tags, "reply-parent-msg-id");
    if valid_parent(parent_id) {
        let mut chars = tag(tags, "reply-parent-msg-body").chars();
        let snippet = std::iter::from_fn(|| match chars.next()? {
            '\\' => Some(match chars.next()? {
                's' | 'r' | 'n' => ' ',
                ':' => ';',
                other => other,
            }),
            ch => Some(ch),
        })
        .take(140)
        .collect();
        let root = tag(tags, "reply-thread-parent-msg-id");
        if valid_parent(root) {
            l.thread_root = Some(root.into());
        }
        l.parent = Some(Box::new(Parent {
            id: parent_id.into(),
            snippet,
        }));
        // Twitch counts the leading mention in native emote offsets.
        if let Some((first, rest)) = text.split_once(' ')
            && first
                .strip_prefix('@')
                .is_some_and(|name| name.eq_ignore_ascii_case(&l.reply_login))
            && !rest.trim().is_empty()
        {
            l.text = rest.trim_start().into();
        }
    }
    l
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(
            Twitch.parse("https://twitch.tv/Example?x").as_deref(),
            Some("example")
        );
        assert!(Twitch.parse("ok\r\nJOIN #abc").is_none());
        assert_eq!(
            YouTube.parse("https://youtu.be/Z123456789_?t=1").unwrap(),
            "Z123456789_"
        );
        assert!(Kick.parse("../x").is_none());
    }
    #[test]
    fn twitch_profile_tags() {
        let line = parse_line(
            "user-id=147;badges=subscriber/96,bits/100,vip/1;subscriber=1;badge-info=subscriber/98;display-name=Alice",
            ":alice!alice",
            "hello",
        );
        assert_eq!(line.author_id(), "147");
        assert_eq!(&*line.badges, "subscriber/96,bits/100,vip/1");
        assert_eq!(line.sub_months, 98);
        assert!(line.subscriber);
    }
    #[test]
    fn emoji() {
        let l = parse_line(
            "display-name=Bob;emotes=25:2-6/12:8-9;color=#FF1122",
            "",
            "😅 Kappa hi",
        );
        assert_eq!(l.color, 0xff1122);
        assert!(l.icons["Kappa"].contains("/25/"));
        assert_eq!(l.icons.len(), 2);
    }
}

#[test]
fn reply_payloads() {
    let id = "885196de-cb67-427a-baa8-82f9b0fcd05f";
    let mut msg = Outgoing {
        text: "hello".into(),
        parent: Some(id.into()),
    };
    assert_eq!(
        msg.twitch("test"),
        format!("@reply-parent-msg-id={id} PRIVMSG #test :hello")
    );
    assert_eq!(msg.kick(42)["reply_to_message_id"], id);
    msg.parent = Some("bogus id".into());
    assert_eq!(msg.twitch("test"), "PRIVMSG #test :hello");
    assert!(msg.kick(42).get("reply_to_message_id").is_none());
    let l = parse_line(
        "reply-parent-user-login=me;display-name=Other",
        ":other!other@host",
        "hello",
    );
    assert_eq!(l.reply_login, "me");
    assert_eq!(l.sender_login, "other");
}

#[test]
fn reply_parent_and_timeout_tags() {
    let id = "885196de-cb67-427a-baa8-82f9b0fcd05f";
    let tags = format!(
        r"reply-parent-msg-id={id};reply-parent-user-login=target;reply-parent-msg-body=Hi\sthere\:\s\\ok;emotes=25:8-12"
    );
    let line = parse_line(&tags, ":sender!sender@host", "@Target Kappa");
    assert_eq!(line.text, "Kappa");
    assert!(line.icons.contains_key("Kappa"));
    let parent = line.parent.unwrap();
    assert_eq!(parent.id, id);
    assert_eq!(parent.snippet, r"Hi there; \ok");
    assert!(parse_line("", ":user!user", "@target hi").parent.is_none());
    assert!(matches!(
        moderation_event("ban-duration=15", "user"),
        Event::Timeout { .. }
    ));
    assert!(matches!(
        moderation_event("target-user-id=1", "user"),
        Event::Clear { .. }
    ));
    assert!(matches!(moderation_event("", ""), Event::Clear { .. }));
}
