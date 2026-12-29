//! Badge metadata stays separate from the bounded, lazy image cache.
use crate::chat::{Event, HTTP, Line, Login, s};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, stream::MaybeTlsStream};

pub struct Badge {
    pub url: String,
    pub title: String,
}
pub type Map = HashMap<String, Badge>;
pub enum Update {
    Global(Arc<Map>),
    Channel(Map),
    Custom(Map),
    Cosmetic(String, Badge),
    Wear(u64, String),
    Remove(u64, String),
}

#[derive(Default)]
pub struct Catalog {
    global: Arc<Map>,
    channel: Map,
    custom: Map,
    cosmetics: Map,
    users: HashMap<u64, String>,
    order: VecDeque<u64>,
}
impl Catalog {
    pub fn apply(&mut self, event: Update) {
        match event {
            Update::Global(m) => self.global = m,
            Update::Channel(m) => self.channel = m,
            Update::Custom(m) => self.custom = m,
            Update::Cosmetic(id, b) => {
                if self.cosmetics.len() < 512 || self.cosmetics.contains_key(&id) {
                    self.cosmetics.insert(id, b);
                }
            }
            Update::Wear(user, id) => {
                if self.users.insert(user, id).is_none() {
                    self.order.push_back(user);
                    if self.order.len() > 2048
                        && let Some(old) = self.order.pop_front()
                    {
                        self.users.remove(&old);
                    }
                }
            }
            Update::Remove(user, id) => {
                if self.users.get(&user) == Some(&id) {
                    self.users.remove(&user);
                    self.order.retain(|v| *v != user);
                }
            }
        }
    }
    pub fn list<'a>(&'a self, line: &'a Line) -> impl Iterator<Item = &'a Badge> {
        let twitch = line.badges.split(',').take(6).filter_map(|key| {
            let (set, _) = key.split_once('/')?;
            self.custom
                .get(set)
                .or_else(|| self.channel.get(key))
                .or_else(|| self.global.get(key))
                .or_else(|| self.global.get(set))
        });
        let seven = line
            .author_id()
            .parse::<u64>()
            .ok()
            .and_then(|id| self.users.get(&id))
            .and_then(|id| self.cosmetics.get(id));
        twitch.chain(seven)
    }
}

const CDN: &str = "https://static-cdn.jtvnw.net/badges/v1/";
fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn twitch_badge(url: &str, title: &str) -> Option<Badge> {
    let (id, _) = url.strip_prefix(CDN)?.split_once('/')?;
    valid(id).then(|| Badge {
        url: format!("{CDN}{id}/2"),
        title: title.chars().take(96).collect(),
    })
}
fn parse_helix(body: &Value) -> Map {
    let mut out = Map::new();
    for group in body["data"].as_array().into_iter().flatten() {
        let set = s(&group["set_id"]);
        for v in group["versions"].as_array().into_iter().flatten() {
            let id = s(&v["id"]);
            if valid(set)
                && valid(id)
                && let Some(b) = twitch_badge(s(&v["image_url_2x"]), s(&v["title"]))
            {
                out.insert(format!("{set}/{id}"), b);
            }
        }
    }
    out
}
fn helix(id: Option<&str>, login: &Login) -> Option<Map> {
    if login.client.is_empty() || login.token.is_empty() {
        return None;
    }
    let req = if let Some(id) = id {
        HTTP.get("https://api.twitch.tv/helix/chat/badges")
            .query("broadcaster_id", id)
    } else {
        HTTP.get("https://api.twitch.tv/helix/chat/badges/global")
    };
    let body = req
        .header("Client-Id", &login.client)
        .header("Authorization", format!("Bearer {}", login.token))
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(3_000_000)
        .read_json::<Value>()
        .ok()?;
    Some(parse_helix(&body))
}
// This public directory lacks version IDs. Only use unambiguous sets
// or tiers that can be identified by their title.
fn guest() -> Option<Map> {
    let body = crate::chat::get("https://api.twitchinsights.net/v1/badges/global").ok()?;
    let mut out = Map::new();
    let rows = body["badges"].as_array()?;
    let mut counts = HashMap::new();
    for row in rows {
        *counts.entry(s(&row["setID"])).or_insert(0) += 1;
    }
    for row in rows {
        let set = s(&row["setID"]);
        let title = s(&row["title"]);
        let key = match set {
            "subscriber" if title == "Subscriber" => set.to_string(),
            "subscriber" => format!("subscriber/{}", title.split('-').next().unwrap_or("")),
            "bits" => format!("bits/{}", title.split_whitespace().last().unwrap_or("")),
            _ if counts[set] == 1 => set.to_string(),
            _ => continue,
        };
        if let Some(b) = twitch_badge(s(&row["imageURL"]), title) {
            out.insert(key, b);
        }
    }
    Some(out)
}
fn global(login: &Login) -> Arc<Map> {
    // Share one global directory across tabs, keeping guest and signed-in results separate.
    type Cached = Option<(Instant, Arc<Map>)>;
    static GLOBAL: Mutex<[Cached; 2]> = Mutex::new([None, None]);
    let mut all = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let slot = &mut all[usize::from(!login.token.is_empty())];
    if let Some((when, map)) = slot
        && when.elapsed() < Duration::from_secs(3600)
    {
        return map.clone();
    }
    let map = Arc::new(
        helix(None, login)
            .filter(|m| !m.is_empty())
            .or_else(guest)
            .unwrap_or_default(),
    );
    if !map.is_empty() {
        *slot = Some((Instant::now(), map.clone()));
    }
    map
}
fn custom(id: &str) -> Option<Map> {
    let v = crate::chat::get(&format!("https://api.frankerfacez.com/v1/room/id/{id}")).ok()?;
    let mut out = Map::new();
    for (set, path, title) in [("moderator", "mod", "Moderator"), ("vip", "vip", "VIP")] {
        let raw = s(&v["room"][format!("{set}_badge")]);
        let prefix = format!("https://cdn.frankerfacez.com/room-badge/{path}/id/{id}/v/");
        if let Some(version) = raw.strip_prefix(&prefix).and_then(|p| p.strip_suffix("/1"))
            && valid(version)
        {
            out.insert(
                set.into(),
                Badge {
                    url: format!("{prefix}{version}/2"),
                    title: title.into(),
                },
            );
        }
    }
    Some(out)
}
pub fn catalog(room: Option<&str>, tx: &SyncSender<Event>, login: &Login) {
    let send = |u| {
        let _ = tx.send(Event::Badges(u));
    };
    thread::scope(|scope| {
        if let Some(id) = room {
            scope.spawn(move || {
                if let Some(m) = helix(Some(id), login) {
                    send(Update::Channel(m));
                }
            });
            scope.spawn(move || {
                if let Some(m) = custom(id) {
                    send(Update::Custom(m));
                }
            });
        }
        send(Update::Global(global(login)));
    });
}

fn seven_event(v: &Value) -> Option<Update> {
    let o = &v["body"]["object"];
    if s(&o["kind"]) != "BADGE" {
        return None;
    }
    match s(&v["type"]) {
        "cosmetic.create" => {
            let data = &o["data"];
            let id = s(&data["id"]);
            let title = data["tooltip"].as_str().unwrap_or_else(|| s(&data["name"]));
            valid(id).then(|| {
                Update::Cosmetic(
                    id.into(),
                    Badge {
                        url: format!("https://cdn.7tv.app/badge/{id}/2x.webp"),
                        title: title.chars().take(96).collect(),
                    },
                )
            })
        }
        event @ ("entitlement.create" | "entitlement.delete") => {
            let account = o["user"]["connections"]
                .as_array()?
                .iter()
                .find(|c| c["platform"] == "TWITCH")?;
            let uid = s(&account["id"]).parse::<u64>().ok()?;
            let id = s(&o["ref_id"]);
            if !valid(id) {
                return None;
            }
            if event == "entitlement.create" {
                Some(Update::Wear(uid, id.into()))
            } else {
                Some(Update::Remove(uid, id.into()))
            }
        }
        _ => None,
    }
}
fn stream(room: &str, tx: &SyncSender<Event>, stop: &mpsc::Receiver<()>) -> Option<()> {
    let (mut ws, _) = tungstenite::connect("wss://events.7tv.io/v3").ok()?;
    if let MaybeTlsStream::NativeTls(t) = ws.get_mut() {
        t.get_ref()
            .set_read_timeout(Some(Duration::from_secs(4)))
            .ok()?;
        t.get_ref()
            .set_write_timeout(Some(Duration::from_secs(5)))
            .ok()?;
    }
    for kind in ["cosmetic.*", "entitlement.*"] {
        let d = json!({"op":35,"d":{"type":kind,"condition":{"ctx":"channel","platform":"TWITCH","id":room}}});
        ws.send(Message::text(d.to_string())).ok()?;
    }
    let mut last = Instant::now();
    while last.elapsed() < Duration::from_secs(150)
        && matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty))
    {
        let msg = match ws.read() {
            Ok(msg) => msg,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            _ => break,
        };
        last = Instant::now();
        if msg.is_close() {
            break;
        }
        if let Ok(text) = msg.to_text()
            && text.len() < 256_000
            && text.contains("BADGE")
            && let Ok(value) = serde_json::from_str::<Value>(text)
            && let Some(update) = seven_event(&value["d"])
        {
            tx.send(Event::Badges(update)).ok()?;
        }
    }
    None
}
// Dropping the sender at the end of the Twitch session stops the listener.
pub fn listen(room: String, tx: SyncSender<Event>) -> mpsc::Sender<()> {
    let (guard, stop) = mpsc::channel();
    thread::spawn(move || {
        let mut delay = 5;
        loop {
            let started = Instant::now();
            stream(&room, &tx, &stop);
            if started.elapsed() > Duration::from_secs(60) {
                delay = 5;
            }
            if !matches!(
                stop.recv_timeout(Duration::from_secs(delay)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
            delay = (delay * 2).min(120);
        }
    });
    guard
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(title: &str) -> Badge {
        Badge {
            url: String::new(),
            title: title.into(),
        }
    }
    #[test]
    fn versions_and_channel_precedence() {
        let data = json!({"data":[{"set_id":"subscriber","versions":[{"id":"12","title":"1 year","image_url_2x":"https://static-cdn.jtvnw.net/badges/v1/sample-id/2"}]}]});
        let mut cat = Catalog::default();
        cat.apply(Update::Global(Arc::new(Map::from([
            ("subscriber/12".into(), sample("global")),
            ("vip/1".into(), sample("VIP")),
        ]))));
        cat.apply(Update::Channel(parse_helix(&data)));
        let line = Line {
            badges: "subscriber/12,invalid/1,vip/1".into(),
            ..Default::default()
        };
        assert_eq!(
            cat.list(&line)
                .map(|b| b.title.as_str())
                .collect::<Vec<_>>(),
            ["1 year", "VIP"]
        );
        cat.apply(Update::Custom(Map::from([(
            "vip".into(),
            sample("custom"),
        )])));
        assert_eq!(cat.list(&line).last().unwrap().title, "custom");
        assert!(twitch_badge("https://example.com/badges/v1/sample-id/2", "Fake").is_none());
    }
    #[test]
    fn cosmetic_entitlements_are_reversible_and_bounded() {
        let mut cat = Catalog::default();
        let mut event = json!({"type":"entitlement.create","body":{"object":{"kind":"BADGE","ref_id":"test","user":{"connections":[{"platform":"TWITCH","id":"42"}]}}}});
        let art = json!({"type":"cosmetic.create","body":{"object":{"kind":"BADGE","data":{"id":"test","tooltip":"Job Application Badge"}}}});
        let line = Line {
            live: Some((Instant::now(), "42".into())),
            ..Default::default()
        };
        cat.apply(seven_event(&event).unwrap());
        cat.apply(seven_event(&art).unwrap());
        assert_eq!(
            cat.list(&line).next().unwrap().title,
            "Job Application Badge"
        );
        event["type"] = json!("entitlement.delete");
        cat.apply(seven_event(&event).unwrap());
        assert_eq!(cat.list(&line).count(), 0);
        for id in 0..3000 {
            cat.apply(Update::Wear(id, "test".into()));
        }
        assert_eq!(cat.users.len(), 2048);
        assert_eq!(cat.order.len(), 2048);
    }
    #[test]
    #[ignore = "Live public badge catalogs and CDN"]
    fn live_public_badges() {
        let global = guest().unwrap();
        let custom = custom("71092938").unwrap();
        for b in [&global["moderator"], &global["vip"], &custom["moderator"]] {
            let bitmap = crate::emotes::fetch(&b.url).unwrap();
            println!("{} {}x{}", b.title, bitmap.w, bitmap.h);
        }
    }
    #[test]
    #[ignore = "Requires an existing Twitch login and matching public client ID"]
    fn live_twitch_badges() {
        let login = crate::auth::restore(crate::chat::Site::Twitch, None).unwrap();
        let global = helix(None, &login).unwrap();
        let channel = helix(Some("71092938"), &login).unwrap();
        println!("global {} channel {}", global.len(), channel.len());
        assert!(global.contains_key("moderator/1"));
        let sub = channel
            .iter()
            .find(|(k, _)| k.starts_with("subscriber/"))
            .unwrap()
            .1;
        assert!(crate::emotes::fetch(&sub.url).is_some());
    }
    #[test]
    #[ignore = "Requires an active 7TV channel"]
    fn live_seven_badges() {
        let (tx, rx) = mpsc::sync_channel(100);
        let _guard = listen("56649026".into(), tx);
        let start = Instant::now();
        let mut cat = Catalog::default();
        while start.elapsed() < Duration::from_secs(90) {
            if let Ok(Event::Badges(u)) = rx.recv_timeout(Duration::from_secs(5)) {
                cat.apply(u);
                if let Some(b) = cat.users.values().find_map(|id| cat.cosmetics.get(id)) {
                    assert!(crate::emotes::fetch(&b.url).is_some());
                    return;
                }
            }
        }
        panic!("No live badge assignment within 90 seconds");
    }
}
