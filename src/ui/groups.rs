use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(site: Site, name: &str) -> (Room, SyncSender<Event>) {
        let (cmd, _) = sync_channel(1);
        let (tx, rx) = sync_channel(400);
        (Room::with_channels(site, name.into(), cmd, rx), tx)
    }

    #[test]
    fn grouping_preserves_sources_and_drafts() {
        let (mut r, _) = fixture(Site::Twitch, "xqc");
        assert!(r.matches_handle(Site::Kick, "xQc"));
        assert!(!r.matches_handle(Site::YouTube, "xqc"));
        assert!(!r.matches_handle(Site::Kick, "other"));
        r.draft = "primary".into();
        r.linked.push(fixture(Site::Kick, "xqc").0);
        r.linked.push(fixture(Site::YouTube, "AbCdef12345").0);
        r.choose(Site::YouTube);
        assert!(r.draft.is_empty());
        assert_eq!(r.title(), "xqc");
        assert_eq!(r.name, "AbCdef12345");
        r.choose(Site::Twitch);
        assert_eq!(r.draft, "primary");
        assert_eq!(r.sources().count(), 3);
        assert!(!r.matches_handle(Site::Kick, "xqc"));
    }

    #[test]
    fn pause_tracks_both_sources_and_moderation() {
        let (mut room, twitch) = fixture(Site::Twitch, "chat");
        let (other, kick) = fixture(Site::Kick, "chat");
        room.linked.push(other);
        room.combined = true;
        let logins = SITES.map(|_| Login {
            token: "fixture".into(),
            expires: u64::MAX,
            ..Default::default()
        });
        for id in ["older", "reading", "below"] {
            twitch
                .send(Event::Chat(Line {
                    id: id.into(),
                    ..Default::default()
                }))
                .unwrap();
        }
        room.poll(true, true, &logins);
        room.scroll_by(1, Instant::now());
        twitch.send(Event::Remove("older".into())).unwrap();
        kick.send(Event::Chat(Line::note("new"))).unwrap();
        room.poll(true, true, &logins);
        assert_eq!(room.scroll.offset, 2.);
        assert_eq!(room.visible()[0].id, "reading");
        room.live();
        assert_eq!(room.visible_len(), 3);
        assert!(room.sources().all(|s| s.held.is_empty()));
    }

    #[test]
    fn combined_gate_selection_and_moderation() {
        let (mut r, twitch) = fixture(Site::Twitch, "demo");
        let (k, kick) = fixture(Site::Kick, "demo");
        r.linked.push(k);
        let mut logins = SITES.map(|_| Login {
            token: "fixture".into(),
            expires: u64::MAX,
            ..Default::default()
        });
        r.restore_mix = true;
        logins[2].expires = 0;
        twitch.send(Event::Chat(Line::note("a"))).unwrap();
        kick.send(Event::Chat(Line {
            text: "b".into(),
            id: "1".into(),
            ..Default::default()
        }))
        .unwrap();
        r.poll(true, true, &logins);
        assert_eq!(r.visible_len(), 1);
        logins[2].expires = u64::MAX;
        twitch.send(Event::Chat(Line::note("c"))).unwrap();
        r.poll(true, true, &logins);
        let rows = r.visible();
        assert_eq!(rows[1].origin, Some(Site::Kick));
        assert_eq!(
            Range(Point(rows[0].seq, 1), Point(rows[2].seq, 1)).text(rows),
            "a\r\nb\r\nc"
        );
        kick.send(Event::Remove("1".into())).unwrap();
        r.poll(true, true, &logins);
        assert_eq!(r.visible_len(), 2);
        for _ in 0..350 {
            kick.send(Event::Chat(Line::note("d"))).unwrap();
        }
        for _ in 0..3 {
            r.poll(true, true, &logins);
        }
        assert_eq!(r.visible().len(), 350);
        logins[1].token.clear();
        r.poll(true, true, &logins);
        assert!(!r.combined);
        assert_eq!(r.visible_len(), 2);
    }

    #[test]
    fn only_selected_tab_responds_to_hover() {
        let rooms = [
            fixture(Site::Kick, "first").0,
            fixture(Site::Twitch, "demo").0,
        ];
        assert_eq!(tabs::hover(722, &rooms, 1, 65, 20), tabs::Action::Select(0));
        assert_eq!(
            tabs::hover(722, &rooms, 1, 190, 20),
            tabs::Action::Select(1)
        );
        assert_eq!(tabs::hover(722, &rooms, 1, 151, 79), tabs::Action::None);
        assert_eq!(tabs::hover(722, &rooms, 1, 151, 43), tabs::Action::None);
    }
}

fn signed_in(logins: &[Login; 3]) -> bool {
    let now = auth::now();
    logins
        .iter()
        .all(|l| !l.token.is_empty() && l.expires > now)
}

impl Room {
    pub(super) fn sources(&self) -> impl Iterator<Item = &Room> {
        std::iter::once(self).chain(&self.linked)
    }
    pub(super) fn source(&self, site: Site) -> Option<&Room> {
        self.sources().find(|s| s.site == site)
    }
    pub(super) fn title(&self) -> &str {
        &self.sources().min_by_key(|s| s.site as usize).unwrap().name
    }
    pub(super) fn matches_handle(&self, site: Site, name: &str) -> bool {
        self.replay.is_none()
            && site != Site::YouTube
            && self.source(site).is_none()
            && self
                .sources()
                .any(|s| s.site != Site::YouTube && s.name.eq_ignore_ascii_case(name))
    }
    // Keep the composing source at the root. Each worker owns its own draft,
    // emote catalog and history, even when chat is displayed together.
    pub(super) fn choose(&mut self, site: Site) {
        self.live();
        self.combined = false;
        self.restore_mix = false;
        if let Some(i) = self.linked.iter().position(|s| s.site == site) {
            let mut links = std::mem::take(&mut self.linked);
            std::mem::swap(self, &mut links[i]);
            self.linked = links;
        }
    }
    pub(super) fn reconnect(&mut self, login: Login) {
        if self.replay.is_some() {
            return;
        }
        if self.site != Site::Twitch {
            self.live()
        }
        let mut next = Room::new(self.site, self.name.clone(), login);
        next.limit = self.limit;
        next.reduced = std::mem::take(&mut self.reduced);
        next.draft = std::mem::take(&mut self.draft);
        next.reply = self.reply.take();
        next.linked = std::mem::take(&mut self.linked);
        next.combined = self.combined;
        next.restore_mix = self.restore_mix;
        if self.site == Site::Twitch {
            next.lines = std::mem::take(&mut self.lines);
            next.held = std::mem::take(&mut self.held);
            next.scroll = std::mem::take(&mut self.scroll);
        }
        *self = next;
    }
    pub(super) fn visible_len(&self) -> usize {
        if self.combined {
            self.sources()
                .map(|s| s.shown(&s.lines))
                .sum::<usize>()
                .min(self.limit)
                + self
                    .sources()
                    .map(|s| s.shown(&s.held))
                    .sum::<usize>()
                    .min(self.limit)
        } else {
            self.shown(&self.lines) + self.shown(&self.held)
        }
    }
    pub(super) fn timeline<'a>(
        held: &'a VecDeque<Line>,
        lines: &'a VecDeque<Line>,
        linked: &'a [Room],
        combined: bool,
        limit: usize,
    ) -> Vec<&'a Line> {
        let mut rows = Vec::new();
        for frozen in [true, false] {
            let start = rows.len();
            rows.extend(
                (if frozen { held } else { lines })
                    .iter()
                    .filter(|l| !l.collapsed),
            );
            if combined {
                for s in linked {
                    rows.extend(
                        (if frozen { &s.held } else { &s.lines })
                            .iter()
                            .filter(|l| !l.collapsed),
                    );
                }
                rows[start..].sort_unstable_by_key(|l: &&Line| l.seq);
                let excess = (rows.len() - start).saturating_sub(limit);
                rows.drain(start..start + excess);
            }
        }
        rows
    }
    pub(super) fn visible(&self) -> Vec<&Line> {
        Self::timeline(
            &self.held,
            &self.lines,
            &self.linked,
            self.combined,
            self.limit,
        )
    }
    pub(super) fn poll(&mut self, active: bool, testing: bool, logins: &[Login; 3]) -> bool {
        let mut dirty = false;
        if !active && self.scroll.automatic() {
            self.live();
        }
        if self.restore_mix && signed_in(logins) && !self.linked.is_empty() {
            self.restore_mix = false;
            self.combined = true;
            self.live();
            dirty = true;
        }
        if self.combined && !signed_in(logins) {
            self.combined = false;
            self.live();
            dirty = true;
        }
        let before = self.visible_len();
        if self.replay.is_some() {
            return dirty | self.poll_replay(Instant::now());
        }
        dirty |= self.tick(active);
        if !testing {
            dirty |= self.metrics.tick(
                self.site,
                &self.name,
                &logins[self.site as usize],
                &self.lines,
            );
        }
        for s in &mut self.linked {
            dirty |= s.tick(false);
            if self.combined && active && self.scroll.offset == 0. {
                self.glide.pending += s.arrivals;
            }
            if !testing {
                dirty |= s
                    .metrics
                    .tick(s.site, &s.name, &logins[s.site as usize], &s.lines);
            }
        }
        self.advance_scroll(before, Instant::now());
        dirty
    }
}

// Keep only the information needed to reconnect. Dropping a closed Room
// releases its workers, message buffers and emote catalog.
pub(super) struct ClosedTab {
    index: usize,
    sources: VecDeque<(Site, String, String)>,
    combined: bool,
}

impl App {
    pub(super) fn remember_closed(&mut self, index: usize) {
        let mut room = self.rooms.remove(index);
        if room.replay.is_some() {
            return;
        }
        let linked = std::mem::take(&mut room.linked);
        let combined = room.combined || room.restore_mix;
        let sources = std::iter::once(room)
            .chain(linked)
            .map(|r| (r.site, r.name, r.draft))
            .collect();
        if self.closed.len() >= 8 {
            self.closed.pop_front();
        }
        self.closed.push_back(ClosedTab {
            index,
            sources,
            combined,
        });
    }

    fn connect_source(&self, site: Site, name: String) -> Room {
        let mut source = if self.testing {
            Room::with_channels(site, name, sync_channel(1).0, sync_channel(1).1)
        } else {
            Room::new(site, name, self.logins[site as usize].clone())
        };
        source.limit = self.prefs.limit;
        source
    }

    pub(super) unsafe fn reopen_closed(&mut self) {
        let Some(tab) = self.closed.back() else {
            self.say("No recently closed chats");
            return;
        };
        if self.source_count() + tab.sources.len() > 8 {
            self.say("Close a chat first • 8 channels maximum");
            return;
        }
        let tab = self.closed.pop_back().unwrap();
        let mut sources = tab.sources.into_iter().map(|(site, name, draft)| {
            let mut r = self.connect_source(site, name);
            r.draft = draft;
            r
        });
        let mut room = sources.next().unwrap();
        room.linked.extend(sources);
        if tab.combined && !room.linked.is_empty() {
            room.combined = signed_in(&self.logins);
            room.restore_mix = !room.combined;
        }
        self.stash();
        if room.linked.is_empty()
            && let Some(i) = self
                .rooms
                .iter()
                .position(|r| r.matches_handle(room.site, &room.name))
        {
            let site = room.site;
            self.rooms[i].linked.push(room);
            self.rooms[i].choose(site);
            self.select(i);
            return;
        }
        let index = tab.index.min(self.rooms.len());
        self.rooms.insert(index, room);
        self.select(index);
    }

    pub(super) fn source_count(&self) -> usize {
        self.rooms.iter().map(|r| 1 + r.linked.len()).sum()
    }

    pub(super) unsafe fn stash(&mut self) {
        if let Some(r) = self.rooms.get_mut(self.active) {
            r.draft = read(self.input)
        }
        self.active = usize::MAX;
    }
    pub(super) unsafe fn show_source(&mut self, i: usize, site: Site) {
        self.stash();
        self.rooms[i].choose(site);
        self.select(i);
    }
    pub(super) unsafe fn open_source(&mut self, site: Site, name: String) {
        let target = self.link_to.filter(|&i| i < self.rooms.len());
        if let Some(i) = target
            && self.rooms[i].source(site).is_some()
        {
            self.say("This tab already has that platform");
            return;
        }
        let existing = self
            .rooms
            .iter()
            .position(|r| r.source(site).is_some_and(|s| s.name == name));
        if let Some(j) = existing {
            if let Some(i) = target {
                if !self.rooms[j].linked.is_empty() {
                    self.say("Already linked to another streamer");
                    return;
                }
                self.stash();
                let source = self.rooms.remove(j);
                let i = i - usize::from(j < i);
                self.rooms[i].linked.push(source);
                self.select(i);
            } else {
                self.show_source(j, site)
            }
            return;
        }
        if self.source_count() >= 8 {
            self.say("Close a chat first • 8 channels maximum");
            return;
        }
        // A manual reopen must not create a duplicate on the next undo.
        self.closed.retain_mut(|tab| {
            tab.sources.retain(|(s, n, _)| *s != site || n != &name);
            !tab.sources.is_empty()
        });
        let source = self.connect_source(site, name.clone());
        if let Some(i) = target.or_else(|| {
            self.rooms
                .iter()
                .position(|r| r.matches_handle(site, &name))
        }) {
            self.rooms[i].linked.push(source);
            if target.is_some() {
                self.select(i)
            } else {
                self.show_source(i, site)
            }
        } else {
            self.rooms.push(source);
            self.select(self.rooms.len() - 1)
        }
    }
    pub(super) unsafe fn tab_menu(&mut self, i: usize, x: i32, y: i32) {
        let r = &self.rooms[i];
        let mut items = Vec::new();
        for site in SITES {
            items.push(if let Some(s) = r.source(site) {
                format!(
                    "{}Show {site:?} • {}",
                    if site == r.site && !r.combined {
                        "✓ "
                    } else {
                        ""
                    },
                    s.name
                )
            } else {
                format!("Link {site:?} chat…")
            });
        }
        let grouped = !r.linked.is_empty();
        if grouped {
            items.push(if signed_in(&self.logins) {
                format!(
                    "{}Combine chats • Send to {:?}",
                    if r.combined { "✓ " } else { "" },
                    r.site
                )
            } else {
                "Combine chats • Sign in to all three platforms".into()
            });
            items.push(format!("Close {:?} chat only", r.site));
        }
        items.push(format!("Close tab • {}", r.title()));
        let n = self.menu(&items, x, y);
        match n {
            0 => (),
            1..=3 => {
                let site = SITES[n - 1];
                if r.source(site).is_some() {
                    self.show_source(i, site)
                } else {
                    self.select(i);
                    self.start_join();
                    self.link_to = Some(i);
                    self.provider = n - 1;
                    self.say("Enter the channel or live URL to link to this tab");
                }
            }
            4 if grouped => {
                if !signed_in(&self.logins) {
                    self.accounts();
                    return;
                }
                self.rooms[i].combined = true;
                self.rooms[i].live();
                self.select(i);
            }
            5 if grouped => {
                let site = r.site;
                let next = r.linked[0].site;
                self.show_source(i, next);
                self.rooms[i].linked.retain(|s| s.site != site);
            }
            _ => self.close(i),
        }
    }
}

pub(super) unsafe fn check_reopen(a: &mut App) {
    a.rooms.clear();
    a.closed.clear();
    a.select(0);
    a.open_source(Site::Twitch, "first".into());
    set(a.input, "draft one");
    a.open_source(Site::Kick, "first".into());
    set(a.input, "draft two");
    a.open_source(Site::Twitch, "second".into());
    set(a.input, "draft three");
    a.secondary(65, 20, true);
    assert_eq!(read(a.input), "draft three");
    assert!(a.key_with_modifiers(87, true, false));
    assert!(a.joining && a.rooms.is_empty());
    assert!(a.key_with_modifiers(84, true, true));
    assert!(!a.joining && read(a.input) == "draft three");
    assert!(a.key_with_modifiers(84, true, true));
    assert_eq!(a.rooms[0].name, "first");
    assert_eq!(a.rooms[0].site, Site::Kick);
    assert_eq!(read(a.input), "draft two");
    assert_eq!(a.rooms[0].linked[0].draft, "draft one");
    assert_eq!(a.rooms[1].draft, "draft three");
    a.close(1);
    a.open_source(Site::Twitch, "second".into());
    assert!(a.closed.is_empty());
    assert!(a.key_with_modifiers(84, true, true));
    assert!(!a.joining && a.rooms.len() == 2);
    assert!(a.key_with_modifiers(84, true, false));
    assert!(a.joining);
}
