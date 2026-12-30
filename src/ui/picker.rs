use super::*;
use crate::catalog::{Entry, Provider};
use grid::{Grid, Row};

#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    pub(super) dirty: bool,
    pub(super) grid: Grid,
    pub(super) dragging: Option<i32>,
    query: String,
    provider: Option<Provider>,
    revision: u64,
    scroll: i32,
    hovered: Option<usize>,
    preview: Option<usize>,
    cols: usize,
}

#[derive(Clone, Copy)]
struct Panel {
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    top: i32,
    end: i32,
    cols: usize,
    cell: i32,
}
impl Panel {
    fn new(w: i32, h: i32) -> Self {
        let width = (w - 24).clamp(200, 462);
        let x = w - width - 12;
        let bottom = h - composer_height() - 8;
        let y = (bottom - 506).max(91);
        let cols = ((width - 28) / 58).max(1) as usize;
        Self {
            x,
            y,
            w: width,
            bottom,
            top: y + 96,
            end: bottom - if bottom - y < 290 { 44 } else { 70 },
            cols,
            cell: (width - 28) / cols as i32,
        }
    }
    fn inside(self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.bottom).contains(&y)
    }
    fn height(self) -> i32 {
        (self.end - self.top).max(1)
    }
    fn track(self, p: &Picker) -> (i32, i32, i32) {
        let max = (p.grid.height - self.height()).max(0);
        let len =
            (self.height() * self.height() / p.grid.height.max(1)).clamp(18, self.height().max(18));
        let pos = self.top + p.scroll * (self.height() - len) / max.max(1);
        (pos, len, max)
    }
    fn hit(self, p: &Picker, x: i32, y: i32) -> Option<usize> {
        if !(self.top..self.end).contains(&y) || x < self.x + 12 || x >= self.x + self.w - 16 {
            return None;
        }
        p.grid.hit(
            ((x - self.x - 12) / self.cell) as usize,
            y - self.top + p.scroll,
        )
    }
}

fn tabs_for(site: Site) -> &'static [Option<Provider>] {
    use Provider::*;
    match site {
        Site::Twitch => &[
            None,
            Some(Twitch),
            Some(Seven),
            Some(Bttv),
            Some(Ffz),
            Some(Emoji),
        ],
        Site::Kick => &[None, Some(Kick), Some(Emoji)],
        Site::YouTube => &[None, Some(YouTube), Some(Emoji)],
    }
}
impl Picker {
    fn items<'a>(&self, room: &'a Room) -> &'a [Entry] {
        if self.provider == Some(Provider::Emoji) {
            &grid::EMOJI
        } else {
            &room.catalog.items
        }
    }
}

pub(super) unsafe fn image(
    dc: HDC,
    cache: &mut Cache,
    emoji: &mut emoji::Cache,
    entry: &Entry,
    cx: i32,
    cy: i32,
    size: i32,
    animate: &mut bool,
) {
    if entry.provider == Provider::Emoji {
        if !emoji.draw(dc, &entry.name, cx - size / 2, cy - size / 2, size) {
            label(
                dc,
                cx - size / 2,
                cy - size / 2,
                size,
                size,
                &entry.name,
                WHITE,
                true,
            );
        }
    } else if let Some(b) = cache.get(&entry.url) {
        let max = b.w.max(b.h).max(1);
        let (w, h) = ((b.w * size / max).max(1), (b.h * size / max).max(1));
        icon(dc, b, cx - w / 2, cy - h / 2, w, h);
        *animate |= b.animated();
    } else {
        round(dc, cx - 11, cy - 11, 22, 22, 7, 0x26262a, 0x303034)
    }
}

impl App {
    unsafe fn panel(&self) -> Panel {
        let mut r = RECT::default();
        GetClientRect(self.hw, &mut r);
        Panel::new(r.right, r.bottom)
    }
    pub(super) unsafe fn place_search(&self, w: i32, h: i32) {
        let p = Panel::new(w, h);
        MoveWindow(self.search, p.x + 48, p.y + 23, p.w - 112, 24, 1);
    }
    pub(super) unsafe fn open_picker(&mut self) {
        self.card = None;
        if self.rooms.is_empty() {
            self.start_join();
            return;
        }
        if self.joining {
            self.cancel_join()
        }
        self.notice.clear();
        self.picker = Picker {
            open: true,
            dirty: true,
            ..Default::default()
        };
        set(self.search, "");
        if !self.testing {
            ShowWindow(self.search, SW_SHOW);
        }
        SetFocus(self.search);
        self.refresh_picker();
    }
    pub(super) unsafe fn close_picker(&mut self) {
        if !self.picker.open {
            return;
        }
        self.picker.open = false;
        if self.picker.dragging.take().is_some() {
            ReleaseCapture();
        }
        ShowWindow(self.search, SW_HIDE);
        SetFocus(self.input);
        self.update()
    }
    pub(super) unsafe fn refresh_picker(&mut self) {
        if !self.picker.open {
            return;
        }
        let Some(room) = self.rooms.get(self.active) else {
            self.close_picker();
            return;
        };
        let q = read(self.search);
        let panel = self.panel();
        let p = &mut self.picker;
        if p.query != q {
            p.query = q;
            p.scroll = 0;
            p.dirty = true;
        }
        if p.dirty
            || (p.provider != Some(Provider::Emoji) && p.revision != room.catalog.revision)
            || p.cols != panel.cols
        {
            p.cols = panel.cols;
            p.dirty = false;
            p.revision = room.catalog.revision;
            p.grid.rebuild(
                &room.catalog,
                &self.library,
                &p.query,
                p.provider,
                &room.name,
                p.cols,
            );
            p.hovered = None;
            p.preview = p.grid.rows.iter().find_map(|r| match r {
                Row::Cells { items, .. } => items.first().copied(),
                _ => None,
            });
            p.scroll = p.scroll.min((p.grid.height - panel.height()).max(0));
            self.update();
        }
    }
    pub(super) unsafe fn filter_picker(&mut self, filter: Option<Provider>) {
        self.picker.provider = filter;
        self.picker.dirty = true;
        self.picker.scroll = 0;
        self.refresh_picker()
    }
    pub(super) unsafe fn favorite_emote(&mut self, i: usize) {
        if let Some(e) = self
            .rooms
            .get(self.active)
            .and_then(|r| self.picker.items(r).get(i))
        {
            self.library.toggle(e);
            self.picker.dirty = true;
            self.refresh_picker();
            self.picker.preview = Some(i);
            self.update()
        }
    }
    pub(super) unsafe fn choose_emote(&mut self, i: usize, keep: bool) {
        let Some(e) = self
            .rooms
            .get(self.active)
            .and_then(|r| self.picker.items(r).get(i))
        else {
            return;
        };
        if !completion::insert(self.input, &e.name) {
            self.say("Not enough room in the message");
            return;
        }
        self.completion = Default::default();
        self.history.reset();
        self.library.picked(&[e]);
        if !keep {
            self.close_picker()
        } else {
            self.picker.preview = Some(i);
            self.update()
        }
    }
    pub(super) unsafe fn complete_emote(&mut self, reverse: bool) -> bool {
        let Some(room) = self.rooms.get(self.active) else {
            return false;
        };
        if let Some(i) = self
            .completion
            .complete(self.input, &room.catalog, &self.library, reverse)
        {
            self.library.picked(&[&room.catalog.items[i]]);
            self.history.reset();
            self.update();
            return true;
        }
        false
    }
    pub(super) unsafe fn picker_scroll(&mut self, delta: i32) {
        let panel = self.panel();
        let max = panel.track(&self.picker).2;
        self.picker.scroll = (self.picker.scroll + delta).clamp(0, max);
        self.picker.hovered = None;
        self.update()
    }
    pub(super) unsafe fn picker_move(&mut self, x: i32, y: i32) {
        let g = self.panel();
        let p = &mut self.picker;
        if let Some(dy) = p.dragging {
            if GetCapture() != self.hw {
                p.dragging = None;
                return;
            }
            let (_, len, max) = g.track(p);
            p.scroll = ((y - g.top - dy).clamp(0, (g.height() - len).max(0)) * max
                / (g.height() - len).max(1))
            .clamp(0, max);
            self.update();
            return;
        }
        let hit = g.hit(p, x, y);
        if p.hovered != hit {
            p.hovered = hit;
            if p.provider != Some(Provider::Emoji)
                && let Some(e) = hit.and_then(|i| self.rooms.get(self.active)?.catalog.items.get(i))
            {
                self.cache.promote(&e.url);
            }
            if hit.is_some() {
                p.preview = hit;
            }
            self.update()
        }
    }
    pub(super) unsafe fn picker_click(&mut self, x: i32, y: i32, right: bool) -> bool {
        let g = self.panel();
        if !g.inside(x, y) {
            return false;
        }
        self.refresh_picker();
        if y < g.y + 62 {
            if x > g.x + g.w - 50 {
                self.close_picker()
            } else {
                SetFocus(self.search);
            }
        } else if y < g.top {
            let tabs = tabs_for(self.rooms[self.active].site);
            let i = ((x - g.x - 10).max(0) * tabs.len() as i32 / (g.w - 20)) as usize;
            if let Some(t) = tabs.get(i) {
                self.filter_picker(*t)
            }
        } else if y >= g.end {
            if let Some(i) = self.picker.preview {
                if x > g.x + g.w - 58 || right {
                    self.favorite_emote(i)
                } else {
                    self.choose_emote(i, GetKeyState(16) < 0)
                }
            }
        } else if x >= g.x + g.w - 16 {
            let (pos, len, max) = g.track(&self.picker);
            if max > 0 {
                if (pos..pos + len).contains(&y) {
                    self.picker.dragging = Some(y - pos);
                    SetCapture(self.hw);
                } else {
                    self.picker_scroll(if y < pos { -g.height() } else { g.height() })
                }
            }
        } else if let Some(i) = g.hit(&self.picker, x, y) {
            if right {
                self.favorite_emote(i)
            } else {
                self.choose_emote(i, GetKeyState(16) < 0)
            }
        }
        true
    }
    pub(super) unsafe fn picker_key(&mut self, k: u32) -> bool {
        match k {
            27 => self.close_picker(),
            13 => {
                self.refresh_picker();
                if let Some(i) = self.picker.preview {
                    self.choose_emote(i, GetKeyState(16) < 0)
                }
            }
            9 => {
                let tabs = tabs_for(self.rooms[self.active].site);
                let i = tabs
                    .iter()
                    .position(|t| *t == self.picker.provider)
                    .unwrap_or(0);
                self.filter_picker(
                    tabs[(i + if GetKeyState(16) < 0 {
                        tabs.len() - 1
                    } else {
                        1
                    }) % tabs.len()],
                )
            }
            38 | 40 | 33 | 34 => self.picker_scroll(match k {
                38 => -60,
                40 => 60,
                33 => -self.panel().height(),
                _ => self.panel().height(),
            }),
            _ => return false,
        }
        true
    }
    pub(super) unsafe fn draw_picker(&mut self, dc: HDC, w: i32, h: i32) {
        self.refresh_picker();
        let Some(room) = self.rooms.get(self.active) else {
            return;
        };
        let g = Panel::new(w, h);
        let p = &mut self.picker;
        let items = p.items(room);
        let (x, y, r) = (g.x, g.y, g.x + g.w);
        let surface = 0x111113;
        let edge = 0x444448;
        let subtle = 0xb5b5bc;
        let light = 0xf3f3f5;
        let save = SaveDC(dc);
        round(dc, x, y, g.w, g.bottom - y, 16, surface, 0x737379);
        round(dc, x + 16, y + 14, g.w - 69, 42, 10, FIELD, 0x59595d);
        glyph::search(dc, x + 33, y + 35, 10, 0xd9d9dd);
        glyph::close(dc, r - 28, y + 35, 9, light);
        let tabs = tabs_for(room.site);
        let tw = (g.w - 20) / tabs.len() as i32;
        rect(dc, x + 12, g.top - 2, g.w - 24, 1, edge);
        for (i, &t) in tabs.iter().enumerate() {
            let tx = x + 10 + tw * i as i32;
            let active = t == p.provider;
            SelectObject(dc, if active { self.small } else { self.body_font });
            label(
                dc,
                tx,
                y + 58,
                tw,
                33,
                t.map(Provider::label).unwrap_or("All"),
                if active { light } else { subtle },
                true,
            );
            if active {
                rect(dc, tx + (tw - 52) / 2, g.top - 4, 52, 3, ACCENT)
            }
        }
        let clip = SaveDC(dc);
        IntersectClipRect(dc, x + 3, g.top, r - 3, g.end);
        if p.grid.rows.is_empty() {
            let msg = if p.provider == Some(Provider::Emoji) {
                "No matching emoji"
            } else if !p.query.is_empty() {
                "No matching emotes"
            } else if room.site == Site::YouTube {
                "No YouTube emotes available"
            } else if room.catalog.items.is_empty() {
                "Waiting for emotes…"
            } else {
                "No emotes for this provider"
            };
            label(dc, x + 12, g.top, g.w - 24, g.height(), msg, subtle, true);
        }
        for row in &p.grid.rows {
            match row {
                Row::Heading { y: offset, text } => {
                    let top = g.top + offset - p.scroll;
                    if top >= g.end {
                        break;
                    }
                    if top + 32 < g.top {
                        continue;
                    }
                    if *offset > 0 {
                        rect(dc, x + 14, top, g.w - 30, 1, 0x313134)
                    }
                    if text == "Favorites" {
                        glyph::star(dc, x + 29, top + 17, 10, ACCENT, true)
                    } else if text == "Recently used" {
                        glyph::clock(dc, x + 29, top + 17, 10, light)
                    } else if p.provider == Some(Provider::Emoji) {
                        glyph::smile(dc, x + 29, top + 17, 10, light)
                    } else {
                        glyph::platform(dc, x + 29, top + 17, 10, room.site)
                    }
                    SelectObject(dc, self.small);
                    label(dc, x + 47, top + 1, g.w - 71, 31, text, light, false);
                }
                Row::Cells {
                    y: offset,
                    items: ids,
                } => {
                    let top = g.top + offset - p.scroll;
                    if top >= g.end {
                        break;
                    }
                    if top + 60 <= g.top {
                        continue;
                    }
                    for (col, &id) in ids.iter().enumerate() {
                        let Some(e) = items.get(id) else {
                            continue;
                        };
                        let cx = x + 12 + col as i32 * g.cell + g.cell / 2;
                        let cy = top + 30;
                        if p.hovered == Some(id) {
                            round(dc, cx - 28, cy - 28, 56, 56, 10, 0x402313, ACCENT)
                        }
                        image(
                            dc,
                            &mut self.cache,
                            &mut self.emoji,
                            e,
                            cx,
                            cy,
                            44,
                            &mut self.animating,
                        );
                    }
                }
            }
        }
        RestoreDC(dc, clip);
        let (pos, len, max) = g.track(p);
        p.scroll = p.scroll.min(max);
        if max > 0 {
            round(
                dc,
                r - 12,
                g.top + 3,
                6,
                g.height() - 6,
                3,
                0x222226,
                0x222226,
            );
            round(
                dc,
                r - 12,
                pos + 2,
                6,
                (len - 4).max(6),
                3,
                0x66666c,
                0x66666c,
            )
        }
        rect(dc, x + 12, g.end, g.w - 24, 1, 0x5b5b60);
        let cy = (g.end + g.bottom) / 2;
        if let Some(e) = p.preview.and_then(|id| items.get(id)) {
            image(
                dc,
                &mut self.cache,
                &mut self.emoji,
                e,
                x + 40,
                cy,
                (g.bottom - g.end - 12).min(48),
                &mut self.animating,
            );
            SelectObject(dc, self.title_font);
            let mut extent = SIZE::default();
            let title = if e.provider == Provider::Emoji {
                emojis::get(&e.name).map_or(e.name.as_str(), |emoji| emoji.name())
            } else {
                &e.name
            };
            let name = wide(title);
            GetTextExtentPoint32W(dc, name.as_ptr(), name.len() as i32 - 1, &mut extent);
            let width = (extent.cx + 4).min(g.w - 210);
            label(dc, x + 77, cy - 16, width, 32, title, light, false);
            SelectObject(dc, self.small);
            let px = x + 87 + width;
            round(dc, px, cy - 13, 68, 26, 7, 0x27272a, 0x424245);
            label(dc, px, cy - 13, 68, 26, e.provider.label(), subtle, true);
            let fav = self.library.favorite(e);
            glyph::star(dc, r - 30, cy, 12, if fav { ACCENT } else { subtle }, fav)
        } else {
            SelectObject(dc, self.body_font);
            label(
                dc,
                x + 14,
                cy - 18,
                g.w - 28,
                36,
                "Right-click to favorite   •   Shift+click to keep open",
                subtle,
                true,
            );
        }
        RestoreDC(dc, save);
    }
}
