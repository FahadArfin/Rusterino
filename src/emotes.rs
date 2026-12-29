use crate::{
    catalog::{Entry, Provider},
    chat::*,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc::SyncSender;

#[derive(Deserialize, Default)]
struct Seven {
    #[serde(default)]
    emotes: Vec<Icon>,
    emote_set: Option<Box<Seven>>,
}
#[derive(Deserialize)]
struct Icon {
    id: String,
    name: String,
}

// Provider responses supply names and IDs only. Never fetch an arbitrary image URL
// from a catalog, or let a catalog inject whitespace or commands into the composer.
fn entry(provider: Provider, channel: bool, name: &str, id: &str) -> Option<Entry> {
    if id.is_empty()
        || id.len() > 96
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || name.is_empty()
        || name.len() > 128
        || name.starts_with('/')
        || name.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let url = match provider {
        Provider::Twitch => {
            format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/1.0")
        }
        Provider::Seven => format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
        Provider::Bttv => format!("https://cdn.betterttv.net/emote/{id}/1x"),
        Provider::Ffz => format!("https://cdn.betterttv.net/frankerfacez_emote/{id}/1"),
        _ => return None,
    };
    Some(Entry {
        name: name.to_owned(),
        url,
        provider,
        channel,
    })
}

fn twitch_entry(e: &Value, channel: bool) -> Option<Entry> {
    // Helix returns a bare id. The public guest catalog provides Twitch CDN links.
    let (name, id) = if let Some(id) = e["id"].as_str() {
        (s(&e["name"]), id)
    } else {
        let path =
            s(&e["urls"][0]["url"]).strip_prefix("https://static-cdn.jtvnw.net/emoticons/v2/")?;
        (s(&e["code"]), path.split_once('/')?.0)
    };
    entry(Provider::Twitch, channel, name, id)
}

fn twitch(id: Option<&str>, login: &Login) -> Vec<Entry> {
    let channel = id.is_some();
    if !login.token.is_empty() && !login.client.is_empty() {
        let url = match id {
            Some(id) => format!("https://api.twitch.tv/helix/chat/emotes?broadcaster_id={id}"),
            None => "https://api.twitch.tv/helix/chat/emotes/global".to_owned(),
        };
        if let Ok(mut res) = HTTP
            .get(url)
            .header("Client-Id", &login.client)
            .header("Authorization", format!("Bearer {}", login.token))
            .call()
            && let Ok(body) = res.body_mut().read_json::<Value>()
            && let Some(rows) = body["data"].as_array()
        {
            return rows
                .iter()
                .filter_map(|e| twitch_entry(e, channel))
                .collect();
        }
    }
    // No authorization headers are sent outside Twitch.
    let path = id
        .map(|id| format!("channel/{id}"))
        .unwrap_or_else(|| "global".into());
    if let Ok(v) = get(&format!("https://emotes.adamcy.pl/v1/{path}/emotes/twitch"))
        && let Some(rows) = v.as_array()
    {
        let list: Vec<_> = rows
            .iter()
            .filter_map(|e| twitch_entry(e, channel))
            .collect();
        if channel || !list.is_empty() {
            return list;
        }
    }
    if channel {
        return Vec::new();
    }
    // A small usable set even when the guest directory is temporarily unavailable.
    [
        ("Kappa", "25"),
        ("LUL", "425618"),
        ("PogChamp", "305954156"),
        ("HeyGuys", "30259"),
        ("4Head", "354"),
        ("Kreygasm", "41"),
        ("ResidentSleeper", "245"),
        ("SeemsGood", "64138"),
        ("NotLikeThis", "58765"),
        ("KappaPride", "55338"),
        ("VoHiYo", "81274"),
        ("CoolStoryBob", "123171"),
    ]
    .into_iter()
    .filter_map(|(name, id)| entry(Provider::Twitch, false, name, id))
    .collect()
}

fn seven(id: Option<&str>) -> Vec<Entry> {
    let path = id
        .map(|id| format!("users/twitch/{id}"))
        .unwrap_or_else(|| "emote-sets/global".into());
    let Ok(mut res) = HTTP.get(format!("https://7tv.io/v3/{path}")).call() else {
        return Vec::new();
    };
    // 7TV channel responses can be several MB. Retain only enabled emote IDs and aliases.
    let Ok(mut data) = res
        .body_mut()
        .with_config()
        .limit(12_000_000)
        .read_json::<Seven>()
    else {
        return Vec::new();
    };
    if let Some(set) = data.emote_set.take() {
        data = *set
    }
    data.emotes
        .into_iter()
        .filter_map(|e| entry(Provider::Seven, id.is_some(), &e.name, &e.id))
        .collect()
}
fn ffz_entry(e: &Value, channel: bool) -> Option<Entry> {
    let id = e["id"].as_u64()?;
    let mut icon = entry(Provider::Ffz, channel, s(&e["code"]), &id.to_string())?;
    if e["animated"] == true {
        icon.url = format!("https://cdn.betterttv.net/frankerfacez_emote/{id}/animated/1");
    }
    Some(icon)
}

fn betterttv(id: Option<&str>, ffz: bool) -> Vec<Entry> {
    let base = if ffz { "frankerfacez/" } else { "" };
    let path = id
        .map(|id| format!("users/twitch/{id}"))
        .unwrap_or_else(|| "emotes/global".into());
    let Ok(v) = get(&format!("https://api.betterttv.net/3/cached/{base}{path}")) else {
        return Vec::new();
    };
    [&v, &v["sharedEmotes"], &v["channelEmotes"]]
        .into_iter()
        .flat_map(|rows| rows.as_array().into_iter().flatten())
        .filter_map(|e| {
            if ffz {
                ffz_entry(e, id.is_some())
            } else {
                entry(Provider::Bttv, id.is_some(), s(&e["code"]), s(&e["id"]))
            }
        })
        .collect()
}

pub fn catalog(id: &str, tx: SyncSender<Event>, login: Login) {
    // Each provider can publish immediately even if another service is slow.
    // The payload is metadata only. The UI requests images for visible cells.
    let room = id.parse::<u64>().ok().filter(|&n| n > 0).map(|_| id);
    let publish = |load: &dyn Fn(Option<&str>) -> Vec<Entry>| {
        for channel in std::iter::once(None).chain(room.map(Some)) {
            let items = load(channel);
            if !items.is_empty() && tx.send(Event::Emotes(items)).is_err() {
                break;
            }
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(|| crate::badges::catalog(room, &tx, &login));
        scope.spawn(|| publish(&|id| twitch(id, &login)));
        scope.spawn(|| publish(&|id| betterttv(id, true)));
        scope.spawn(|| publish(&|id| betterttv(id, false)));
        publish(&seven);
    });
}

#[test]
fn provider_metadata() {
    let helix = serde_json::json!({"name":"Kappa","id":"25"});
    let guest = serde_json::json!({"code":"Kappa","urls":[{"url":"https://static-cdn.jtvnw.net/emoticons/v2/25/default/light/1.0"}]});
    let a = twitch_entry(&helix, false).unwrap();
    let b = twitch_entry(&guest, true).unwrap();
    assert_eq!(a.url, b.url);
    assert!(!a.channel && b.channel);
    assert_eq!(a.name, "Kappa");
    assert!(entry(Provider::Seven, false, "Foo", "../../bad").is_none());
    assert!(entry(Provider::Bttv, true, "two words", "12").is_none());
    assert!(entry(Provider::Ffz, true, "/command", "12").is_none());
    let invalid = serde_json::json!({"code":"Kappa","urls":[{"url":"https://example.org/25"}]});
    assert!(twitch_entry(&invalid, false).is_none());
    let mut ffz = serde_json::json!({"code":"fallDamage","id":739826,"animated":true});
    assert!(
        ffz_entry(&ffz, true)
            .unwrap()
            .url
            .ends_with("/739826/animated/1")
    );
    ffz["animated"] = false.into();
    assert!(ffz_entry(&ffz, true).unwrap().url.ends_with("/739826/1"));
}
struct ScaledFrame {
    index: usize,
    image: image::RgbaImage,
}
pub struct Bitmap {
    scaled: Option<ScaledFrame>,
    pub deferred: bool,
    pub w: i32,
    pub h: i32,
    frames: Vec<(u64, Vec<u8>)>,
    start: std::time::Instant,
    extra: usize,
}
use image::{AnimationDecoder, ImageDecoder};
use std::sync::atomic::{AtomicUsize, Ordering};
static EXTRA_BYTES: AtomicUsize = AtomicUsize::new(0);
// 7TV wide emotes commonly use 192x64 frames at 2x.
fn animation_fits(w: u32, h: u32) -> bool {
    w.max(h) <= 256 && w * h <= 32768
}
// Allow wide 2x animations more of the same shared pool.
const EMOTE_FRAME_BUDGET: usize = 1_024_000;
const SHARED_FRAME_BUDGET: usize = 4_000_000;

// Keep native 2x detail, including 3:1 wide 7TV artwork. Bound larger
// inputs before storing them. Chat does its final resize at display size.
fn bounded_image(img: image::DynamicImage) -> image::DynamicImage {
    if img.width() > 192 || img.height() > 64 {
        img.resize(192, 64, image::imageops::FilterType::Triangle)
    } else {
        img
    }
}
fn preview_frame(frame: image::Frame) -> image::DynamicImage {
    let img = image::DynamicImage::ImageRgba8(frame.into_buffer());
    // 162x54 keeps 30 wide frames within the budget, with the first frame
    // stored separately. Square emotes retain the full 64px source.
    if img.width() > 162 || img.height() > 64 {
        img.resize(162, 64, image::imageops::FilterType::CatmullRom)
    } else {
        img
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        EXTRA_BYTES.fetch_sub(self.extra, Ordering::Relaxed);
    }
}
impl Bitmap {
    pub fn discard_animation(&mut self) -> usize {
        self.frames.truncate(1);
        self.deferred = true;
        let bytes = std::mem::take(&mut self.extra);
        EXTRA_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        bytes
    }
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
    fn frame_index(&self) -> usize {
        let period = self.frames.last().unwrap().0;
        let at = self.start.elapsed().as_millis() as u64 % period;
        self.frames.partition_point(|f| f.0 <= at)
    }
    pub fn pixels(&self) -> &[u8] {
        &self.frames[self.frame_index()].1
    }
    pub fn clear_scaled(&mut self) {
        self.scaled = None;
    }
    // GDI stretches AlphaBlend sources without smooth interpolation. Filter
    // premultiplied BGRA pixels once per visible frame and blend at 1:1.
    pub fn chat_pixels(&mut self, w: i32, h: i32) -> &[u8] {
        let index = self.frame_index();
        if (w, h) == (self.w, self.h) {
            self.scaled = None;
            return &self.frames[index].1;
        }
        let dims = (w as u32, h as u32);
        if !self
            .scaled
            .as_ref()
            .is_some_and(|s| s.index == index && s.image.dimensions() == dims)
        {
            let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
                self.w as u32,
                self.h as u32,
                self.frames[index].1.as_slice(),
            )
            .unwrap();
            let mut image = image::imageops::resize(
                &src,
                dims.0,
                dims.1,
                image::imageops::FilterType::CatmullRom,
            );
            // Cubic interpolation can overshoot alpha near transparent edges.
            for px in image.pixels_mut() {
                let a = px[3];
                for c in &mut px.0[..3] {
                    *c = (*c).min(a);
                }
            }
            self.scaled = Some(ScaledFrame { index, image });
        }
        self.scaled.as_ref().unwrap().image.as_raw()
    }
    fn new(img: image::DynamicImage) -> Self {
        let (w, h) = (img.width() as i32, img.height() as i32);
        Self {
            w,
            h,
            deferred: false,
            frames: vec![(100, pixels(img))],
            scaled: None,
            start: std::time::Instant::now(),
            extra: 0,
        }
    }
    fn thin(&mut self, bytes: usize) {
        let before = self.frames.len();
        for pair in self.frames.chunks_exact_mut(2) {
            pair[0].0 = pair[1].0;
        }
        let mut keep = false;
        self.frames.retain(|_| {
            keep = !keep;
            keep
        });
        let released = (before - self.frames.len()) * bytes;
        self.extra -= released;
        EXTRA_BYTES.fetch_sub(released, Ordering::Relaxed);
    }
    pub(crate) fn decode(frames: image::Frames<'_>) -> Option<Self> {
        let mut iter = frames.into_iter();
        let first = iter.next()?.ok()?;
        let delay = |f: &image::Frame| {
            let (n, d) = f.delay().numer_denom_ms();
            u64::from((n / d.max(1)).clamp(20, 10000))
        };
        let mut elapsed = delay(&first);
        let original = first.buffer().dimensions();
        let mut out = Self::new(preview_frame(first));
        out.frames[0].0 = elapsed;
        let bytes = out.frames[0].1.len();
        let budget = (bytes * 32).clamp(400_000, EMOTE_FRAME_BUDGET);
        // Sample across the entire loop instead of replaying only its opening.
        // Bound both the work done on untrusted files and the retained pixels.
        let max_frames = (6_000_000 / (original.0 * original.1).max(1)).min(360) as usize;
        let mut stride = 1;
        for (index, f) in iter.take(max_frames - 1).enumerate() {
            let Ok(f) = f else { break };
            if f.buffer().dimensions() != original {
                break;
            }
            elapsed += delay(&f);
            let number = index + 1;
            if number % stride != 0 {
                out.frames.last_mut()?.0 = elapsed;
                continue;
            }
            if out.extra + bytes > budget {
                out.thin(bytes);
                stride *= 2;
                if number % stride != 0 {
                    out.frames.last_mut()?.0 = elapsed;
                    continue;
                }
            }
            let reserve = || {
                EXTRA_BYTES
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                        (used + bytes <= SHARED_FRAME_BUDGET).then_some(used + bytes)
                    })
                    .is_ok()
            };
            if !reserve() {
                out.deferred = true;
                if out.frames.len() < 4 {
                    break;
                }
                out.thin(bytes);
                stride *= 2;
                if number % stride != 0 {
                    out.frames.last_mut()?.0 = elapsed;
                    continue;
                }
                if !reserve() {
                    break;
                }
            }
            out.extra += bytes;
            out.frames.push((elapsed, pixels(preview_frame(f))));
        }
        Some(out)
    }
}
#[cfg(test)]
pub fn fetch(url: &str) -> Option<Bitmap> {
    fetch_cached(url, None)
}
pub fn fetch_cached(url: &str, store: Option<&crate::emote_disk::Store>) -> Option<Bitmap> {
    if let Some(photo) = url.strip_prefix("avatar:") {
        return decode_image(&download(photo)?, true);
    }
    // Share one high-resolution thumbnail between chat and the picker.
    let larger = [
        ("/1x.webp", "/2x.webp"),
        ("/dark/1.0", "/dark/2.0"),
        ("/1x", "/2x"),
        ("/1", "/2"),
    ]
    .iter()
    .find_map(|(end, replacement)| {
        url.strip_suffix(end)
            .map(|base| format!("{base}{replacement}"))
    });
    let fetch = || {
        let exact = |url: &str| {
            let data = download(url)?;
            Some((decode(&data)?, data))
        };
        larger.as_deref().and_then(exact).or_else(|| exact(url))
    };
    match store {
        Some(cache) => cache.load(url, fetch, decode),
        None => fetch().map(|(image, _)| image),
    }
}
fn download(url: &str) -> Option<Vec<u8>> {
    HTTP.get(url)
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(crate::emote_disk::MAX_FILE)
        .read_to_vec()
        .ok()
}
fn decode(data: &[u8]) -> Option<Bitmap> {
    decode_image(data, false)
}
fn decode_image(data: &[u8], photo: bool) -> Option<Bitmap> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8_000_000);
    if photo {
        // One static, square avatar at the largest profile display size.
        r.limits(limits);
        return Some(Bitmap::new(r.decode().ok()?.resize_to_fill(
            108,
            108,
            image::imageops::FilterType::Triangle,
        )));
    }
    if r.format() == Some(image::ImageFormat::Gif) {
        let mut gif = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data)).ok()?;
        gif.set_limits(limits.clone()).ok()?;
        let (w, h) = gif.dimensions();
        if animation_fits(w, h) {
            return Bitmap::decode(gif.into_frames());
        }
    }
    if r.format() == Some(image::ImageFormat::WebP) {
        let mut webp = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(data)).ok()?;
        webp.set_limits(limits.clone()).ok()?;
        let (w, h) = webp.dimensions();
        if animation_fits(w, h) && webp.has_animation() {
            return Bitmap::decode(webp.into_frames());
        }
    }
    r.limits(limits);
    let img = r.decode().ok()?;
    Some(Bitmap::new(bounded_image(img)))
}
fn pixels(img: image::DynamicImage) -> Vec<u8> {
    let mut pixels = img.into_rgba8().into_raw();
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
        for j in 0..3 {
            p[j] = (p[j] as u16 * p[3] as u16 / 255) as u8;
        }
    }
    pixels
}

#[test]
fn profile_photo_has_separate_pixel_budget() {
    let mut data = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(200, 200)
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    let photo = decode_image(data.get_ref(), true).unwrap();
    assert_eq!((photo.w, photo.h), (108, 108));
    assert_eq!(decode(data.get_ref()).unwrap().h, 64);
}

#[test]
fn chat_filters_transparent_edges_and_reuses_only_the_current_size() {
    let mut raw = image::RgbaImage::new(2, 1);
    raw.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    raw.put_pixel(1, 0, image::Rgba([0, 0, 255, 0]));
    let mut b = Bitmap::new(image::DynamicImage::ImageRgba8(raw));
    let data = b.chat_pixels(7, 3);
    assert_eq!(data.len(), 7 * 3 * 4);
    assert!(data.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    assert!(data.chunks_exact(4).all(|p| p[0] == 0 && p[2] <= p[3]));
    let ptr = data.as_ptr();
    assert_eq!(b.chat_pixels(7, 3).as_ptr(), ptr);
    assert_eq!(b.chat_pixels(4, 2).len(), 32);
    assert_eq!(b.chat_pixels(2, 1), [0, 0, 255, 255, 0, 0, 0, 0]);
    assert!(b.scaled.is_none());
}

#[test]
fn animation_budget_and_format() {
    let mut data = vec![];
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
        for red in [255, 0] {
            let buf = image::RgbaImage::from_pixel(16, 16, image::Rgba([red, 12, 0, 255]));
            encoder.encode_frame(image::Frame::new(buf)).unwrap();
        }
    }
    let b = decode(&data).unwrap();
    assert!(b.animated());
    assert_eq!(&b.frames[0].1[..4], &[0, 12, 255, 255]);
    assert_eq!(b.extra, 1024);
    assert!(decode(b"invalid").is_none());
}

#[test]
fn large_gif_preserves_animation_and_respects_frame_budget() {
    let mut data = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
        for red in [255, 0] {
            let frame = image::RgbaImage::from_pixel(112, 112, image::Rgba([red, 0, 0, 255]));
            encoder.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    let gif = decode(&data).unwrap();
    assert_eq!((gif.w, gif.h), (64, 64));
    assert!(gif.animated());
    assert_eq!(gif.extra, 64 * 64 * 4);
    assert_eq!(&gif.frames[0].1[..4], &[0, 0, 255, 255]);
    assert_eq!(&gif.frames[1].1[..4], &[0, 0, 0, 255]);
    let frames = image::Frames::new(Box::new(
        (0..90).map(|_| Ok(image::Frame::new(image::RgbaImage::new(80, 40)))),
    ));
    let long = Bitmap::decode(frames).unwrap();
    assert!(long.animated());
    assert!(long.extra <= EMOTE_FRAME_BUDGET);
    assert_eq!(long.frames.last().unwrap().0, 90 * 20);
    assert!(long.frames.windows(2).all(|pair| pair[0].0 < pair[1].0));
}

#[test]
fn animated_webp_keeps_wide_source_detail_and_delays() {
    // Wrap two lossless frames in a small animated WebP container. No CDN
    // or external fixture is required for this regression test.
    fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
        out.extend(tag);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if !body.len().is_multiple_of(2) {
            out.push(0)
        }
    }
    let mut body = b"WEBP".to_vec();
    chunk(&mut body, b"VP8X", &[2, 0, 0, 0, 191, 0, 0, 63, 0, 0]);
    chunk(&mut body, b"ANIM", &[0; 6]);
    for (red, delay) in [(120, 40), (240, 90)] {
        let mut still = Vec::new();
        let rgba = image::RgbaImage::from_pixel(192, 64, image::Rgba([red, 0, 0, 255]));
        image::codecs::webp::WebPEncoder::new_lossless(&mut still)
            .encode(&rgba, 192, 64, image::ExtendedColorType::Rgba8)
            .unwrap();
        let mut frame = vec![0, 0, 0, 0, 0, 0, 191, 0, 0, 63, 0, 0, delay, 0, 0, 2];
        frame.extend(&still[12..]);
        chunk(&mut body, b"ANMF", &frame);
    }
    let mut data = Vec::new();
    chunk(&mut data, b"RIFF", &body);
    let img = decode(&data).unwrap();
    assert_eq!((img.w, img.h), (162, 54));
    assert_eq!(img.frames.len(), 2);
    assert_eq!((img.frames[0].0, img.frames[1].0), (40, 130));
    assert_eq!(&img.frames[0].1[..4], &[0, 0, 120, 255]);
    assert_eq!(&img.frames[1].1[..4], &[0, 0, 240, 255]);
}

#[test]
#[ignore = "Downloads public 7TV animations"]
fn live_wide_animations() {
    for (name, id) in [
        ("wideVIBE", "01GGFPGYZ000004XB2WH9DEQF5"),
        ("xqcDance", "01JQFCAM13J6FP4FW9VNXGJ280"),
        ("AlertTheCatStartsItsEngine", "01J08EFB980006QBT86J9820X1"),
    ] {
        let b = fetch(&format!("https://cdn.7tv.app/emote/{id}/1x.webp")).unwrap();
        println!(
            "{name} {}x{} - {} frames, {} ms",
            b.w,
            b.h,
            b.frames.len(),
            b.frames.last().unwrap().0
        );
        assert!(b.animated() && b.frames.iter().any(|(_, pixels)| *pixels != b.frames[0].1));
        assert!(b.extra <= EMOTE_FRAME_BUDGET);
    }
}
