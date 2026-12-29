//! Small antialiased glyphs. Render once per size and tint, then composite
//! directly onto the chat back buffer without relying on a symbol font.
use super::*;
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Reply,
    Update,
    Copy,
    Smile,
    Search,
    Clock,
    Star(bool),
    Close,
    Logo,
    People,
    Eye,
    User,
    Plus,
    Sword,
    Signal,
    Platform(Site),
}

type Pt = (f32, f32);

// Geometry is expressed in a 24 x 24 view box.
fn distance((x, y): Pt, (a, b): Pt) -> f32 {
    ((x - a).powi(2) + (y - b).powi(2)).sqrt()
}

fn stroke((x, y): Pt, (a, b): Pt, (c, d): Pt, radius: f32) -> bool {
    let (dx, dy) = (c - a, d - b);
    let t = (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
    distance((x, y), (a + t * dx, b + t * dy)) <= radius
}

fn polygon((x, y): Pt, path: &[Pt], outline: bool) -> bool {
    let mut inside = false;
    let mut prev = path[path.len() - 1];
    for &p in path {
        if outline {
            if stroke((x, y), prev, p, 1.) {
                return true;
            }
        } else if (prev.1 > y) != (p.1 > y)
            && x < (p.0 - prev.0) * (y - prev.1) / (p.1 - prev.1) + prev.0
        {
            inside = !inside;
        }
        prev = p;
    }
    inside
}

fn covers(shape: Shape, p: Pt) -> bool {
    let (x, y) = p;
    let ring = |center: Pt, r: f32, w: f32| (distance(p, center) - r).abs() <= w;
    let circle = |center: Pt, r: f32| distance(p, center) <= r;
    let box_at = |left, top, right, bottom| x >= left && y >= top && x < right && y < bottom;
    let person = |x0: f32, size: f32| {
        ring((x0, 7.), size * 4.3, 0.95)
            || (y <= 21.5 && ring((x0, 21.5), size * 7.4, 0.95))
            || stroke(p, (x0 - size * 7.4, 21.5), (x0 + size * 7.4, 21.5), 0.95)
    };
    match shape {
        Shape::Copy => {
            let frame = |a: f32| {
                let dx = x - x.clamp(a + 2., a + 11.);
                let dy = y - y.clamp(a + 2., a + 11.);
                ((dx * dx + dy * dy).sqrt() - 2.).abs() <= 1.05
            };
            frame(8.) || (frame(3.) && (x < 5.5 || y < 5.5))
        }
        Shape::Update => {
            stroke(p, (12., 4.), (12., 20.), 2.25)
                || stroke(p, (5., 11.), (12., 4.), 2.25)
                || stroke(p, (19., 11.), (12., 4.), 2.25)
        }
        Shape::Reply => {
            stroke(p, (9., 4.), (3., 10.), 1.1)
                || stroke(p, (3., 10.), (9., 16.), 1.1)
                || stroke(p, (3., 10.), (14., 10.), 1.1)
                || (x >= 14. && y <= 17. && ring((14., 17.), 7., 1.1))
                || stroke(p, (21., 17.), (21., 20.), 1.1)
        }
        Shape::Smile => {
            ring((12., 12.), 10.25, 1.1)
                || circle((8.4, 9.5), 1.28)
                || circle((15.6, 9.5), 1.28)
                || (y >= 14.4 && ring((12., 12.), 5.1, 1.))
                || circle((7.5, 14.4), 1.)
                || circle((16.5, 14.4), 1.)
        }
        Shape::Search => ring((10., 10.), 8., 1.15) || stroke(p, (15.7, 15.7), (22., 22.), 1.2),
        Shape::Clock => {
            ring((12., 12.), 10.3, 1.)
                || stroke(p, (12., 6.), (12., 12.), 1.)
                || stroke(p, (12., 12.), (16., 14.6), 1.)
        }
        Shape::Star(filled) => polygon(
            p,
            &[
                (12., 1.5),
                (15.4, 8.4),
                (23., 9.5),
                (17.5, 14.8),
                (18.8, 22.3),
                (12., 18.8),
                (5.2, 22.3),
                (6.5, 14.8),
                (1., 9.5),
                (8.6, 8.4),
            ],
            !filled,
        ),
        Shape::Close => {
            stroke(p, (3., 3.), (21., 21.), 1.35) || stroke(p, (3., 21.), (21., 3.), 1.35)
        }
        Shape::Plus => {
            stroke(p, (2., 12.), (22., 12.), 1.25) || stroke(p, (12., 2.), (12., 22.), 1.25)
        }
        Shape::Sword => {
            polygon(
                p,
                &[(6., 14.), (18., 2.), (23., 1.), (22., 6.), (10., 18.)],
                false,
            ) || stroke(p, (4., 12.), (12., 20.), 1.55)
                || stroke(p, (8., 16.), (3., 21.), 1.65)
                || circle((3., 21.), 2.25)
        }
        Shape::Logo => {
            let outer = circle((12.1, 11.7), 11.4)
                || polygon(p, &[(2., 16.), (0., 23.1), (12., 23.1), (12., 16.)], false);
            let inner =
                circle((12.1, 11.6), 5.9) || polygon(p, &[(7., 13.), (6., 18.), (12., 16.)], false);
            outer && (!inner || stroke(p, (11.8, 17.8), (13.5, 15.8), 1.3))
        }
        Shape::People => {
            person(8., 0.87)
                || (x > 13.4 && ring((16., 7.), 3.7, 0.95))
                || (x > 15.8 && y < 21.5 && ring((16., 21.5), 6.5, 0.95))
                || stroke(p, (16.7, 21.5), (22.5, 21.5), 0.95)
        }
        Shape::User => person(12., 1.),
        Shape::Eye => {
            let arc = distance(((x - 12.).abs(), (y - 12.).abs()), (0., -6.));
            ((arc - 12.5).abs() < 0.93 && (x - 12.).abs() <= 11.7) || ring((12., 12.), 3.25, 0.9)
        }
        Shape::Signal => (0..4).any(|i| {
            let center = 3. + 6. * i as f32;
            stroke(p, (center, 17. - 5. * i as f32), (center, 21.), 1.65)
        }),
        Shape::Platform(Site::Twitch) => {
            polygon(
                p,
                &[
                    (3., 0.),
                    (23., 0.),
                    (23., 14.),
                    (17., 20.),
                    (12., 20.),
                    (8., 24.),
                    (5., 24.),
                    (5., 20.),
                    (0., 20.),
                    (0., 5.),
                ],
                false,
            ) && (!polygon(
                p,
                &[
                    (5., 2.),
                    (21., 2.),
                    (21., 13.),
                    (17., 17.),
                    (12., 17.),
                    (8., 21.),
                    (8., 17.),
                    (5., 17.),
                ],
                false,
            ) || box_at(10., 5., 12., 12.)
                || box_at(15., 5., 17., 12.))
        }
        Shape::Platform(Site::Kick) => {
            let col = (x * 9. / 24.) as u32;
            let row = ((y - 1.) * 7. / 22.) as u32;
            y >= 1.
                && y < 23.
                && [
                    0b111001110,
                    0b111011100,
                    0b111111000,
                    0b111110000,
                    0b111111000,
                    0b111011100,
                    0b111001110,
                ][row as usize]
                    & (256 >> col)
                    != 0
        }
        Shape::Platform(Site::YouTube) => {
            distance(p, (x.clamp(4.5, 19.5), y.clamp(7.8, 16.2))) <= 4.1
                && !polygon(p, &[(10., 8.), (10., 16.), (17., 12.)], false)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Key(Shape, i32, u32);

impl Key {
    fn pixel(self, x: i32, y: i32) -> u32 {
        let Key(shape, r, color) = self;
        let mut n = 0;
        for i in 0..4 {
            for j in 0..4 {
                let coord = |v, s| ((v * 4 + s) as f32 + 0.5) * 3. / r as f32;
                n += u32::from(covers(shape, (coord(x, i), coord(y, j))));
            }
        }
        // Little-endian top-down DIBs require premultiplied BGRA.
        let component = |v: u32| (n * v + 8) / 16;
        (component(255) << 24)
            | (component(color >> 16 & 255) << 16)
            | (component(color >> 8 & 255) << 8)
            | component(color & 255)
    }
}

struct Raster {
    key: Key,
    source: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}
impl Raster {
    unsafe fn new(dc: HDC, key: Key) -> Option<Self> {
        let size = key.1 * 2;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() {
            return None;
        }
        let source = CreateCompatibleDC(dc);
        if source.is_null() {
            DeleteObject(bmp);
            return None;
        }
        for y in 0..size {
            for x in 0..size {
                bits.cast::<u32>()
                    .add((y * size + x) as usize)
                    .write(key.pixel(x, y));
            }
        }
        let old = SelectObject(source, bmp);
        Some(Self {
            key,
            source,
            bmp,
            old,
        })
    }
}
impl Drop for Raster {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.source, self.old);
            DeleteDC(self.source);
            DeleteObject(self.bmp);
        }
    }
}

thread_local! {
    static RASTERS:RefCell<VecDeque<Raster>>=const{RefCell::new(VecDeque::new())};
}

unsafe fn draw(dc: HDC, cx: i32, cy: i32, r: i32, color: u32, shape: Shape) {
    if !(1..=64).contains(&r) {
        return;
    }
    let key = Key(shape, r, color);
    RASTERS.with_borrow_mut(|cache| {
        let source = if let Some(hit) = cache.iter().find(|item| item.key == key) {
            hit.source
        } else {
            let Some(item) = Raster::new(dc, key) else {
                return;
            };
            let source = item.source;
            if cache.len() >= 48 {
                cache.pop_front();
            }
            cache.push_back(item);
            source
        };
        AlphaBlend(
            dc,
            cx - r,
            cy - r,
            r * 2,
            r * 2,
            source,
            0,
            0,
            r * 2,
            r * 2,
            BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1,
            },
        );
    });
}

macro_rules! glyph {
    ($name:ident,$shape:ident) => {
        pub(super) unsafe fn $name(dc: HDC, cx: i32, cy: i32, r: i32, color: u32) {
            draw(dc, cx, cy, r, color, Shape::$shape);
        }
    };
}
glyph!(smile, Smile);
glyph!(reply, Reply);
glyph!(update, Update);
glyph!(copy, Copy);
glyph!(search, Search);
glyph!(clock, Clock);
glyph!(close, Close);
glyph!(logo, Logo);
glyph!(people, People);
glyph!(eye, Eye);
glyph!(user, User);
glyph!(plus, Plus);
glyph!(sword, Sword);
glyph!(signal, Signal);

pub(super) unsafe fn star(dc: HDC, cx: i32, cy: i32, r: i32, color: u32, filled: bool) {
    draw(dc, cx, cy, r, color, Shape::Star(filled))
}
pub(super) unsafe fn platform_tinted(dc: HDC, cx: i32, cy: i32, r: i32, site: Site, color: u32) {
    draw(dc, cx, cy, r, color, Shape::Platform(site))
}
pub(super) unsafe fn platform(dc: HDC, cx: i32, cy: i32, r: i32, site: Site) {
    let color = match site {
        Site::Twitch => 0xc6a4ff,
        Site::Kick => 0x53fc18,
        Site::YouTube => 0xff4545,
    };
    platform_tinted(dc, cx, cy, r, site, color)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glyph_edges_use_premultiplied_alpha() {
        let key = Key(Shape::Smile, 12, 0xff8000);
        assert_eq!(key.pixel(0, 0), 0);
        assert_eq!(key.pixel(12, 12), 0);
        let mut partial = false;
        for y in 0..24 {
            for x in 0..24 {
                let p = key.pixel(x, y);
                let a = p >> 24;
                partial |= (1..255).contains(&a);
                assert_eq!((p >> 16) & 255, a);
                assert_eq!(p & 255, 0);
            }
        }
        assert!(partial);
    }
}
