//! A single ephemeral profile, scoped to one chat source. History is read
//! from the moderated room buffers, never copied into a separate transcript.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Details {
    avatar: String,
    created: String,
    followers: Option<u64>,
}
fn avatar(site: Site, raw: &str) -> String {
    let Ok(url) = url::Url::parse(raw) else {
        return String::new();
    };
    let allowed = match site {
        Site::Twitch => &["jtvnw.net", "twitchcdn.net"][..],
        Site::Kick => &["kick.com"][..],
        Site::YouTube => &["ggpht.com", "googleusercontent.com"][..],
    };
    if url.scheme() == "https"
        && url.host_str().is_some_and(|host| {
            allowed
                .iter()
                .any(|base| host == *base || host.ends_with(&format!(".{base}")))
        })
    {
        format!("avatar:{raw}")
    } else {
        String::new()
    }
}
fn lookup(
    site: Site,
    id: &str,
    handle: &str,
    token: &str,
    client: &str,
    tx: &SyncSender<Details>,
) -> Option<()> {
    match site {
        Site::Twitch => {
            let api = |path: &str, param: &str| -> Option<serde_json::Value> {
                HTTP.get(format!("https://api.twitch.tv/helix/{path}"))
                    .query(param, id)
                    .header("Client-Id", client)
                    .header("Authorization", format!("Bearer {token}"))
                    .call()
                    .ok()?
                    .body_mut()
                    .with_config()
                    .limit(128_000)
                    .read_json()
                    .ok()
            };
            let user = api("users", "id")?;
            let u = &user["data"][0];
            if s(&u["id"]) != id {
                return None;
            }
            let mut d = Details {
                avatar: avatar(site, s(&u["profile_image_url"])),
                created: s(&u["created_at"]).get(..10).unwrap_or("").into(),
                followers: None,
            };
            tx.send(Details {
                avatar: d.avatar.clone(),
                created: d.created.clone(),
                followers: None,
            })
            .ok()?;
            d.followers = api("channels/followers", "broadcaster_id")?["total"].as_u64();
            tx.send(d).ok()
        }
        Site::Kick => {
            let v = get(&format!("https://kick.com/api/v2/channels/{handle}")).ok()?;
            if v["user_id"].as_u64()?.to_string() != id {
                return None;
            }
            let u = &v["user"];
            tx.send(Details {
                avatar: avatar(site, s(&u["profile_pic"])),
                created: s(&u["created_at"]).get(..10).unwrap_or("").into(),
                followers: v["followers_count"].as_u64(),
            })
            .ok()
        }
        Site::YouTube => None,
    }
}
fn profile_url(site: Site, handle: &str, id: &str) -> Option<String> {
    match site {
        Site::YouTube
            if !id.is_empty()
                && id.len() <= 64
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) =>
        {
            Some(format!("https://www.youtube.com/channel/{id}"))
        }
        Site::Twitch | Site::Kick if site.parse(handle)?.eq_ignore_ascii_case(handle) => {
            let host = if site == Site::Twitch {
                "www.twitch.tv"
            } else {
                "kick.com"
            };
            Some(format!("https://{host}/{handle}"))
        }
        _ => None,
    }
}
fn handle(l: &Line) -> &str {
    if l.sender_login.is_empty() {
        &l.name
    } else {
        &l.sender_login
    }
}

struct Layout {
    button_y: i32,
    button_h: i32,
    history: i32,
    diameter: i32,
}
impl Layout {
    fn new(h: i32) -> Self {
        if h < 405 {
            Self {
                button_y: 96,
                button_h: 28,
                history: 158,
                diameter: 76,
            }
        } else {
            Self {
                button_y: 142,
                button_h: 32,
                history: 222,
                diameter: 112,
            }
        }
    }
    fn desired(&self, rows: i32) -> i32 {
        (self.history + rows.max(34) + 12).min(520)
    }
}

unsafe fn measure(dc: HDC, text: &str) -> i32 {
    let bytes = wide(text);
    let mut size = SIZE::default();
    GetTextExtentPoint32W(dc, bytes.as_ptr(), bytes.len() as i32 - 1, &mut size);
    size.cx
}

fn joined(date: &str) -> String {
    const MONTH: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    match (
        date.get(..4),
        date.get(5..7).and_then(|m| m.parse::<usize>().ok()),
    ) {
        (Some(year), Some(m @ 1..=12)) => format!("Joined {} {year}", MONTH[m - 1]),
        _ => format!("Joined {date}"),
    }
}

pub(super) struct Card {
    copy_targets: [Option<(i32, i32)>; 2],
    site: Site,
    channel: String,
    id: String,
    login: String,
    name: String,
    role: String,
    seq: u64,
    details: Details,
    rx: Option<Receiver<Details>>,
    link: Option<String>,
    x: i32,
    y: i32,
    scroll: i32,
    max: i32,
    desired_height: i32,
    layout_width: i32,
    heights: HashMap<u64, i32>,
    newest: u64,
    refreshed: Instant,
    feedback: Option<(&'static str, Instant)>,
}
impl Card {
    fn new(l: &Line, room: &Room, x: i32, y: i32) -> Self {
        let site = room.site;
        let id = l.author_id().to_owned();
        let login = handle(l).to_owned();
        let mut roles = vec![];
        if site != Site::YouTube && login.eq_ignore_ascii_case(&room.name) {
            roles.push("Broadcaster".to_owned());
        }
        if l.moderator {
            roles.push("Moderator".into());
        }
        if l.subscriber {
            roles.push(if l.sub_months > 0 {
                format!(
                    "Subscriber · {} month{}",
                    l.sub_months,
                    if l.sub_months == 1 { "" } else { "s" }
                )
            } else if site == Site::YouTube {
                "Member".into()
            } else {
                "Subscriber".into()
            });
        }
        Self {
            copy_targets: [None; 2],
            site,
            channel: room.name.clone(),
            link: profile_url(site, &login, &id),
            id,
            login,
            name: l.name.clone(),
            role: roles.join(" · "),
            seq: l.seq,
            details: Details {
                avatar: avatar(site, l.author_image.as_deref().unwrap_or("")),
                ..Default::default()
            },
            rx: None,
            x,
            y,
            scroll: 0,
            max: 0,
            desired_height: 0,
            layout_width: 0,
            heights: HashMap::new(),
            newest: 0,
            refreshed: Instant::now(),
            feedback: None,
        }
    }
    fn start(&mut self, auth: &Login) {
        if self.id.is_empty()
            || self.site == Site::YouTube
            || (self.site == Site::Twitch && (auth.token.is_empty() || auth.client.is_empty()))
            || self.link.is_none()
        {
            return;
        }
        // Bound concurrent requests even when rapidly switching profiles.
        static ACTIVE: AtomicUsize = AtomicUsize::new(0);
        if ACTIVE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 2).then_some(n + 1)
            })
            .is_err()
        {
            return;
        }
        let (tx, rx) = sync_channel(2);
        self.rx = Some(rx);
        let (site, id, login) = (self.site, self.id.clone(), self.login.clone());
        let (token, client) = if site == Site::Twitch {
            (auth.token.clone(), auth.client.clone())
        } else {
            Default::default()
        };
        thread::spawn(move || {
            lookup(site, &id, &login, &token, &client, &tx);
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        });
    }
    pub(super) fn poll(&mut self) -> bool {
        let mut dirty = self.refreshed.elapsed().as_secs() >= 5;
        if dirty {
            self.refreshed = Instant::now();
        }
        if self
            .feedback
            .is_some_and(|(_, at)| at.elapsed().as_secs() >= 2)
        {
            self.feedback = None;
            dirty = true;
        }
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(d) => {
                    self.details = d;
                    dirty = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    dirty = true;
                }
                _ => {}
            }
        }
        dirty
    }
    fn matches(&self, l: &Line) -> bool {
        if l.origin.is_some_and(|site| site != self.site) || l.name.is_empty() {
            return false;
        }
        if !self.id.is_empty() {
            return l.author_id() == self.id;
        }
        if self.site == Site::YouTube {
            return l.seq == self.seq;
        }
        l.author_id().is_empty() && handle(l).eq_ignore_ascii_case(&self.login)
    }
    fn bounds(&self, w: i32, h: i32) -> (i32, i32, i32, i32) {
        let width = (w - 24).clamp(1, 480);
        let height = (h - 120).clamp(1, self.desired_height.max(Layout::new(h).desired(0)));
        let x = (self.x - 30).clamp(12, (w - width - 12).max(12));
        let y = (self.y - height / 2).clamp(38, (h - height - 80).max(38));
        (x, y, width, height)
    }
    pub(super) fn scroll_by(&mut self, delta: i32) {
        self.scroll = self.scroll.saturating_sub(delta).clamp(0, self.max);
    }
}
impl App {
    pub(super) unsafe fn show_profile(&mut self, seq: u64, x: i32, y: i32) -> bool {
        if self.replaying() {
            return false;
        }
        let Some(room) = self.rooms.get(self.active) else {
            return false;
        };
        let Some(line) = room.visible().into_iter().find(|l| l.seq == seq) else {
            return false;
        };
        if line.name.is_empty() || line.local_echo {
            return false;
        }
        let site = line.origin.unwrap_or(room.site);
        let Some(source) = room.source(site) else {
            return false;
        };
        let mut card = Card::new(line, source, x, y);
        if !self.testing {
            card.start(&self.logins[site as usize]);
        }
        self.card = Some(card);
        self.message_buttons.clear();
        SetFocus(self.hw);
        self.update();
        true
    }
    pub(super) unsafe fn profile_key(&mut self, k: u32) -> bool {
        let Some(card) = &mut self.card else {
            return false;
        };
        match k {
            27 => {
                self.card = None;
                SetFocus(self.input);
            }
            38 => card.scroll_by(36),
            40 => card.scroll_by(-36),
            33 => card.scroll_by(150),
            34 => card.scroll_by(-150),
            36 => card.scroll = 0,
            35 => card.scroll = card.max,
            _ => return false,
        }
        self.update();
        true
    }
    pub(super) unsafe fn profile_click(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some(card) = &mut self.card else { return };
        let (left, top, width, height) = card.bounds(w, h);
        let (dx, dy) = (x - left, y - top);
        let layout = Layout::new(h);
        let copy = card
            .copy_targets
            .iter()
            .position(|p| p.is_some_and(|(cx, cy)| (dx - cx).abs() <= 11 && (dy - cy).abs() <= 10));
        if !(0..width).contains(&dx) || !(0..height).contains(&dy) || (dx >= width - 40 && dy < 40)
        {
            self.card = None;
            SetFocus(self.input);
        } else if let Some(index) = copy {
            let text = if index == 0 { &card.login } else { &card.id };
            let msg = if selection::copy(self.hw, text) {
                "Copied"
            } else {
                "Clipboard busy"
            };
            card.feedback = Some((msg, Instant::now()));
        } else if (layout.button_y..layout.button_y + layout.button_h).contains(&dy) {
            if (20..width / 2 - 5).contains(&dx) {
                let seq = card.seq;
                if self.rooms[self.active]
                    .visible()
                    .iter()
                    .any(|l| l.seq == seq)
                {
                    self.card = None;
                    self.start_reply(seq);
                }
            } else if (width / 2 + 5..width - 20).contains(&dx)
                && let Some(url) = &card.link
                && let Err(err) = auth::open(url)
            {
                card.feedback = Some((err, Instant::now()));
            }
        } else if dx >= width - 18 && dy >= layout.history {
            card.scroll = ((dy - layout.history) as i64 * card.max as i64
                / (height - layout.history - 12).max(1) as i64)
                .min(card.max as i64) as i32;
        }
        self.update();
    }
}
impl App {
    pub(super) unsafe fn draw_profile(&mut self, dc: HDC, w: i32, h: i32) {
        let Some(c) = &mut self.card else { return };
        let Some(source) = self
            .rooms
            .get(self.active)
            .and_then(|r| r.source(c.site))
            .filter(|s| s.name == c.channel)
        else {
            self.card = None;
            return;
        };
        let rows: Vec<_> = source
            .lines
            .iter()
            .rev()
            .chain(source.held.iter().rev())
            .filter(|l| c.matches(l))
            .collect();
        let count = rows.len();
        let can_reply = rows.iter().any(|l| l.seq == c.seq);
        let layout = Layout::new(h);
        if c.desired_height == 0 {
            c.desired_height = layout.desired(count.min(9) as i32 * 31);
        }
        let (x, y, width, height) = c.bounds(w, h);
        if c.layout_width != width || c.heights.len() > source.limit * 2 {
            c.heights.clear();
            c.layout_width = width;
        }
        let right = x + width;
        let bottom = y + height - 12;
        let top = y + layout.history;
        let saved = SaveDC(dc);
        let compact = layout.diameter < 100;
        let small = font(if compact { 14 } else { 15 }, false);
        let strong = font(16, true);
        let heading = font(if compact { 21 } else { 30 }, true);
        let symbols = face(16, false, "Segoe MDL2 Assets");
        let muted = 0xaeb2c1;
        let accent = COLORS[c.site as usize];
        let hot = |left: i32, top: i32, w: i32, h: i32| {
            self.pointer.is_some_and(|(px, py)| {
                (left..left + w).contains(&px) && (top..top + h).contains(&py)
            })
        };
        round(dc, x + 2, y + 4, width, height, 17, 0x060608, 0x060608);
        round(dc, x, y, width, height, 17, 0x121116, 0x52515e);
        let d = layout.diameter;
        let ax = x + 20;
        let ay = y + (layout.button_y - d) / 2;
        round(dc, ax, ay, d, d, d / 2, accent, accent);
        round(dc, ax + 2, ay + 2, d - 4, d - 4, d / 2, 0x292438, 0x292438);
        if !c.details.avatar.is_empty()
            && let Some(b) = self.cache.get(&c.details.avatar)
        {
            let clip = CreateEllipticRgn(ax + 2, ay + 2, ax + d - 2, ay + d - 2);
            let old = SaveDC(dc);
            ExtSelectClipRgn(dc, clip, RGN_AND);
            icon(dc, b, ax + 2, ay + 2, d - 4, d - 4);
            RestoreDC(dc, old);
            DeleteObject(clip);
        } else {
            let mono = font(d / 2, true);
            let prev = SelectObject(dc, mono);
            label(
                dc,
                ax,
                ay,
                d,
                d,
                &c.name.chars().take(1).collect::<String>().to_uppercase(),
                accent,
                true,
            );
            SelectObject(dc, prev);
            DeleteObject(mono);
        }
        glyph::close(
            dc,
            right - 23,
            y + 22,
            8,
            if hot(right - 40, y, 40, 40) {
                WHITE
            } else {
                muted
            },
        );
        let info = ax + d + 16;
        let has_stats = c.details.followers.is_some() || !c.details.created.is_empty();
        let line = if compact { 19 } else { 26 };
        let name_h = if compact { 26 } else { 38 };
        let lines = 1 + i32::from(!c.id.is_empty()) + i32::from(has_stats);
        let name_top = y + (layout.button_y - name_h - lines * line) / 2;
        SelectObject(dc, heading);
        let name_w = measure(dc, &c.name).min(right - info - 100);
        label(
            dc,
            info,
            name_top,
            name_w + 2,
            name_h,
            &c.name,
            WHITE,
            false,
        );
        let cy = name_top + name_h / 2;
        glyph::platform(dc, info + name_w + 20, cy, 10, c.site);
        c.copy_targets = [Some((info + name_w + 48 - x, cy - y)), None];
        let mut row = name_top + name_h;
        SelectObject(dc, small);
        if !c.id.is_empty() {
            let id = format!("ID {}", c.id);
            let len = measure(dc, &id).min(right - info - 72);
            label(dc, info, row, len + 2, line, &id, muted, false);
            c.copy_targets[1] = Some((info + len + 18 - x, row + line / 2 - y));
            row += line;
        }
        for (dx, dy) in c.copy_targets.into_iter().flatten() {
            glyph::copy(
                dc,
                x + dx,
                y + dy,
                8,
                if hot(x + dx - 11, y + dy - 10, 23, 21) {
                    WHITE
                } else {
                    0xc3c1ce
                },
            );
        }
        if !c.role.is_empty() {
            glyph::star(dc, info + 9, row + line / 2, 8, accent, true);
            label(
                dc,
                info + 24,
                row,
                right - info - 40,
                line,
                &c.role,
                accent,
                false,
            );
        } else {
            let sub = if c.rx.is_some() && !has_stats {
                "Loading profile…".into()
            } else if c.login != c.name {
                format!("@{}", c.login)
            } else {
                format!("{:?}  ·  #{}", c.site, c.channel)
            };
            label(dc, info, row, right - info - 20, line, &sub, accent, false);
        }
        row += line;
        let mut stat = info;
        if let Some(n) = c.details.followers {
            glyph::people(dc, stat + 9, row + line / 2, 9, 0xd2cfdb);
            stat += 25;
            SelectObject(dc, strong);
            let num = crate::metrics::compact(n).to_uppercase();
            let len = measure(dc, &num);
            label(dc, stat, row, len + 2, line, &num, WHITE, false);
            stat += len + 5;
            SelectObject(dc, small);
            let word = if n == 1 { "follower" } else { "followers" };
            label(dc, stat, row, 74, line, word, 0xd2cfdb, false);
            stat += measure(dc, word) + 10;
        }
        if !c.details.created.is_empty() {
            if stat != info {
                label(dc, stat, row, 16, line, "·", muted, true);
                stat += 24;
            }
            SelectObject(dc, symbols);
            label(dc, stat, row, 20, line, "\u{e787}", 0xd2cfdb, true);
            SelectObject(dc, small);
            label(
                dc,
                stat + 25,
                row,
                right - stat - 39,
                line,
                &joined(&c.details.created),
                0xd2cfdb,
                false,
            );
        }
        let by = y + layout.button_y;
        let bh = layout.button_h;
        for (left, end, text, enabled) in [
            (ax, x + width / 2 - 5, "Reply", can_reply),
            (
                x + width / 2 + 5,
                right - 20,
                "View profile",
                c.link.is_some(),
            ),
        ] {
            let primary = left == ax;
            let over = enabled && hot(left, by, end - left, bh);
            let (fill, border, tint) = if !enabled {
                (0x222128, 0x34333b, 0x83818c)
            } else if primary {
                let color = if over { 0xd5baff } else { 0xc09afa };
                (color, color, 0x191024)
            } else if over {
                (0x393742, 0x64616f, WHITE)
            } else {
                (0x292831, 0x474550, WHITE)
            };
            round(dc, left, by, end - left, bh, 9, fill, border);
            SelectObject(dc, strong);
            let len = measure(dc, text);
            let start = (end + left - len - 24) / 2;
            if primary {
                glyph::reply(dc, start + 9, by + bh / 2, 9, tint);
            } else {
                SelectObject(dc, symbols);
                label(dc, start, by, 18, bh, "\u{e8a7}", tint, true);
                SelectObject(dc, strong);
            }
            label(dc, start + 24, by, len + 2, bh, text, tint, false);
        }
        let divider = by + bh + if compact { 6 } else { 15 };
        rect(dc, ax, divider, width - 40, 1, 0x41404b);
        let title = "Recent messages";
        SelectObject(dc, strong);
        let len = measure(dc, title);
        label(
            dc,
            ax,
            divider + 1,
            len + 2,
            top - divider - 1,
            title,
            WHITE,
            false,
        );
        SelectObject(dc, small);
        let summary = format!("·   {count}   /   #{}", source.name);
        label(
            dc,
            ax + len + 12,
            divider + 1,
            right - ax - len - 32,
            top - divider - 1,
            c.feedback.map_or(summary.as_str(), |t| t.0),
            if c.feedback.is_some() { accent } else { muted },
            false,
        );
        IntersectClipRect(dc, x + 12, top, right - 14, bottom);
        if count == 0 {
            label(
                dc,
                x + 14,
                top,
                width - 28,
                40,
                "No messages left in this channel’s buffer",
                muted,
                true,
            );
        }
        let mut cursor = top - c.scroll;
        let text_x = x + 89;
        let newest = rows.first().map_or(0, |l| l.seq);
        for l in rows {
            // Avoid measuring every offscreen message on each animation frame.
            if let Some(&height) = c.heights.get(&l.seq)
                && (cursor >= bottom || cursor + height <= top)
            {
                cursor += height;
                continue;
            }
            let start = cursor;
            cursor += 4;
            if start + 34 >= top && start < bottom {
                SelectObject(dc, small);
                let ago = match l.live.as_ref().map(|(t, _)| t.elapsed().as_secs()) {
                    None => "Earlier".into(),
                    Some(0..=9) => "Now".into(),
                    Some(n @ 10..=59) => format!("{n}s ago"),
                    Some(n @ 60..=3599) => format!("{}m ago", n / 60),
                    Some(n) => format!("{}h ago", n / 3600),
                };
                label(dc, ax, cursor, 64, 23, &ago, muted, false);
            }
            SelectObject(dc, strong);
            let author = format!("{}:", l.name);
            let len = measure(dc, &author).min(128);
            if cursor + 24 > top && cursor < bottom {
                label(dc, text_x, cursor, len + 2, 23, &author, 0x69e8c3, false);
            }
            SelectObject(dc, self.body_font);
            let mut pen = text_x + len + 6;
            for word in l.text.split_whitespace() {
                let url = self
                    .prefs
                    .emotes
                    .then(|| l.icons.get(word).or_else(|| source.icons.get(word)))
                    .flatten();
                let mut extent = SIZE::default();
                let bytes = wide(word);
                GetTextExtentPoint32W(dc, bytes.as_ptr(), bytes.len() as i32 - 1, &mut extent);
                let visible = cursor + 52 >= top && cursor < bottom;
                let bitmap = if visible {
                    url.and_then(|url| self.cache.get(url))
                } else {
                    None
                };
                let available = (right - 22 - text_x).max(1);
                if bitmap.is_none() && extent.cx > available {
                    // Long URLs and unbroken scripts still need to be readable.
                    for ch in word.chars() {
                        let mut units = [0; 2];
                        let encoded = ch.encode_utf16(&mut units);
                        GetTextExtentPoint32W(
                            dc,
                            encoded.as_ptr(),
                            encoded.len() as i32,
                            &mut extent,
                        );
                        if pen > text_x && pen + extent.cx > right - 22 {
                            cursor += 25;
                            pen = text_x;
                        }
                        if cursor + 24 > top && cursor < bottom {
                            SetTextColor(dc, rgb(WHITE));
                            TextOutW(dc, pen, cursor + 1, encoded.as_ptr(), encoded.len() as i32);
                        }
                        pen += extent.cx;
                    }
                    pen += 5;
                    continue;
                }
                let ww = bitmap
                    .map_or(extent.cx, |b| 22 * b.w / b.h.max(1))
                    .min(available);
                if pen > text_x && pen + ww > right - 22 {
                    cursor += 25;
                    pen = text_x;
                }
                if cursor + 24 > top && cursor < bottom {
                    if let Some(b) = bitmap {
                        self.animating |= b.animated();
                        icon(dc, b, pen, cursor, ww, 22);
                    } else {
                        label(
                            dc,
                            pen,
                            cursor,
                            ww + 2,
                            23,
                            word,
                            if replies::mention(word).is_some() {
                                replies::mention_color(source, word).unwrap_or(0xa7cfff)
                            } else {
                                WHITE
                            },
                            false,
                        );
                    }
                }
                pen += ww + 5;
            }
            cursor += 27;
            let measured = cursor - start;
            c.heights.insert(l.seq, measured);
            if c.scroll > 0 && c.newest > 0 && l.seq > c.newest {
                c.scroll += measured;
                cursor -= measured;
                self.animating = true;
            }
        }
        c.newest = newest;
        let full = cursor - top + c.scroll;
        if layout.desired(full) != c.desired_height {
            c.desired_height = layout.desired(full);
            self.animating = true;
        }
        let view = (bottom - top).max(1);
        c.max = (full - view).max(0);
        if c.scroll > c.max {
            c.scroll = c.max;
            self.animating = true;
        }
        RestoreDC(dc, saved);
        DeleteObject(strong);
        DeleteObject(heading);
        DeleteObject(symbols);
        DeleteObject(small);
        if c.max > 0 {
            let thumb = (view * view / full).max(12);
            round(
                dc,
                right - 10,
                top + ((view - thumb) as i64 * c.scroll as i64 / c.max as i64) as i32,
                4,
                thumb,
                2,
                0x737686,
                0x737686,
            );
        }
    }
}

pub(super) unsafe fn check(a: &mut App, w: i32, h: i32) {
    let name = a
        .selection
        .spans
        .iter()
        .find(|s| s.point == Point(1, 0))
        .unwrap();
    a.click(name.left + 2, name.top + 5);
    let dc = GetDC(a.hw);
    a.paint(dc, w, h);
    let card = a.card.as_ref().unwrap();
    assert_eq!(card.name, "viewer");
    assert!(card.copy_targets[0].is_some());
    assert_eq!(card.copy_targets[1].is_some(), !card.id.is_empty());
    assert_eq!(
        a.rooms[0].lines.iter().filter(|l| card.matches(l)).count(),
        2
    );
    assert!(a.selection.anchor.is_none());
    a.paint(dc, 480, 320);
    assert!(a.key(35));
    assert!(a.card.as_ref().unwrap().scroll > 0);
    assert!(a.key(27));
    assert!(a.card.is_none());
    assert!(a.show_profile(1, 25, 150));
    a.paint(dc, w, h);
    let (x, y, _, _) = a.card.as_ref().unwrap().bounds(w, h);
    a.profile_click(x + 110, y + Layout::new(h).button_y + 12, w, h);
    assert!(a.card.is_none());
    assert_eq!(a.rooms[0].reply.as_ref().unwrap().seq, 1);
    a.cancel_reply();
    a.paint(dc, w, h);
    ReleaseDC(a.hw, dc);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_sizes_and_dates() {
        for h in [320, 400, 405, 680] {
            let layout = Layout::new(h);
            assert!(layout.button_y + layout.button_h < layout.history);
            assert!(layout.history + 12 + 30 <= h - 120);
            assert!(layout.desired(10000) <= 520);
        }
        assert_eq!(joined("2018-07-10"), "Joined Jul 2018");
        assert_eq!(joined("2018-00-10"), "Joined 2018-00-10");
    }
    #[test]
    fn separate_ids_and_platforms() {
        let mut room = Room::with_channels(
            Site::Twitch,
            "demo".into(),
            sync_channel(1).0,
            sync_channel(1).1,
        );
        let mut l = Line {
            name: "same".into(),
            origin: Some(Site::Twitch),
            initial_user: Some("42".into()),
            ..Default::default()
        };
        let card = Card::new(&l, &room, 50, 200);
        l.name = "renamed".into();
        l.live = Some((Instant::now(), "42".into()));
        assert!(card.matches(&l));
        l.origin = Some(Site::Kick);
        assert!(!card.matches(&l));
        l.origin = Some(Site::Twitch);
        l.live = Some((Instant::now(), "43".into()));
        assert!(!card.matches(&l));
        room.lines.push_back(l);
        assert!(!room.lines.iter().any(|l| card.matches(l)));
    }
    #[test]
    fn moderated_history_removes_live_and_paused_messages() {
        let (send, events) = sync_channel(4);
        let mut room = Room::with_channels(Site::Twitch, "demo".into(), sync_channel(1).0, events);
        let msg = |id: &str| {
            Event::Chat(Line {
                name: "Alice".into(),
                id: id.into(),
                initial_user: Some("21".into()),
                ..Default::default()
            })
        };
        send.send(msg("first")).unwrap();
        room.tick(false);
        let card = Card::new(&room.lines[0], &room, 10, 10);
        room.held = std::mem::take(&mut room.lines);
        send.send(msg("second")).unwrap();
        room.tick(false);
        let count = |r: &Room| r.visible().into_iter().filter(|l| card.matches(l)).count();
        assert_eq!(count(&room), 2);
        send.send(Event::Remove("first".into())).unwrap();
        room.tick(false);
        assert_eq!(count(&room), 1);
        send.send(Event::Clear {
            login: "different_login".into(),
            user_id: "21".into(),
        })
        .unwrap();
        room.tick(false);
        assert_eq!(count(&room), 0);
    }
    #[test]
    fn links_are_provider_scoped() {
        assert!(profile_url(Site::Twitch, "../test", "").is_none());
        assert!(profile_url(Site::YouTube, "same", "abc?redirect").is_none());
        assert_eq!(
            profile_url(Site::YouTube, "same", "UC_abc").unwrap(),
            "https://www.youtube.com/channel/UC_abc"
        );
        assert!(avatar(Site::Twitch, "https://fakejtvnw.net/avatar").is_empty());
        assert!(!avatar(Site::Twitch, "https://static-cdn.jtvnw.net/user.png").is_empty());
    }
}
