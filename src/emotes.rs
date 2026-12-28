use crate::chat::*;
use serde::Deserialize;
use std::{collections::HashMap, sync::mpsc::SyncSender};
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
pub fn catalog(id: &str, tx: SyncSender<Event>) {
    let mut map = HashMap::new();
    for global in [true, false] {
        if !global
            && (id.parse::<u64>().is_err() || tx.send(Event::Emotes(HashMap::new())).is_err())
        {
            return;
        }
        for ffz in [false, true] {
            let base = if ffz { "frankerfacez/" } else { "" };
            let path = if global {
                "emotes/global".into()
            } else {
                format!("users/twitch/{id}")
            };
            if let Ok(v) = get(&format!("https://api.betterttv.net/3/cached/{base}{path}")) {
                for rows in [&v, &v["sharedEmotes"], &v["channelEmotes"]] {
                    for e in rows.as_array().into_iter().flatten() {
                        let key = s(&e["code"]);
                        if key.is_empty() {
                            continue;
                        }
                        let url = if ffz {
                            format!("https://cdn.betterttv.net/frankerfacez_emote/{}/1", e["id"])
                        } else {
                            format!("https://cdn.betterttv.net/emote/{}/1x", s(&e["id"]))
                        };
                        map.insert(key.to_owned(), url);
                    }
                }
            }
        }
        if tx.send(Event::Emotes(std::mem::take(&mut map))).is_err() {
            return;
        }
        let path = if global {
            "emote-sets/global".into()
        } else {
            format!("users/twitch/{id}")
        };
        if let Ok(mut res) = HTTP.get(format!("https://7tv.io/v3/{path}")).call()
            && let Ok(mut data) = res
                .body_mut()
                .with_config()
                .limit(12_000_000)
                .read_json::<Seven>()
        {
            if let Some(set) = data.emote_set.take() {
                data = *set
            }
            for icon in data.emotes {
                map.insert(
                    icon.name,
                    format!("https://cdn.7tv.app/emote/{}/1x.webp", icon.id),
                );
            }
        }
        if tx.send(Event::Emotes(std::mem::take(&mut map))).is_err() {
            return;
        }
    }
}
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    frames: Vec<(u64, Vec<u8>)>,
    start: std::time::Instant,
    extra: usize,
}
use image::{AnimationDecoder, ImageDecoder};
use std::sync::atomic::{AtomicUsize, Ordering};
static EXTRA_BYTES: AtomicUsize = AtomicUsize::new(0);
impl Drop for Bitmap {
    fn drop(&mut self) {
        EXTRA_BYTES.fetch_sub(self.extra, Ordering::Relaxed);
    }
}
impl Bitmap {
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
    pub fn pixels(&self) -> &[u8] {
        let period = self.frames.last().unwrap().0;
        let at = self.start.elapsed().as_millis() as u64 % period;
        &self.frames[self.frames.partition_point(|f| f.0 <= at)].1
    }
    fn new(img: image::DynamicImage) -> Self {
        let (w, h) = (img.width() as i32, img.height() as i32);
        Self {
            w,
            h,
            frames: vec![(100, pixels(img))],
            start: std::time::Instant::now(),
            extra: 0,
        }
    }
    fn decode(frames: image::Frames<'_>) -> Option<Self> {
        let mut iter = frames.into_iter();
        let first = iter.next()?.ok()?;
        let delay = |f: &image::Frame| {
            let (n, d) = f.delay().numer_denom_ms();
            u64::from((n / d.max(1)).clamp(20, 10000))
        };
        let mut elapsed = delay(&first);
        let mut out = Self::new(first.into_buffer().into());
        out.frames[0].0 = elapsed;
        let bytes = out.frames[0].1.len();
        for f in iter.take(89) {
            let Ok(f) = f else { break };
            if f.buffer().dimensions() != (out.w as u32, out.h as u32)
                || out.extra + bytes > 400_000
                || EXTRA_BYTES
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                        (used + bytes <= 4_000_000).then_some(used + bytes)
                    })
                    .is_err()
            {
                break;
            }
            out.extra += bytes;
            elapsed += delay(&f);
            out.frames.push((elapsed, pixels(f.into_buffer().into())));
        }
        Some(out)
    }
}
pub fn fetch(url: &str) -> Option<Bitmap> {
    let data = HTTP
        .get(url)
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(1_000_000)
        .read_to_vec()
        .ok()?;
    decode(&data)
}
fn decode(data: &[u8]) -> Option<Bitmap> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8_000_000);
    if r.format() == Some(image::ImageFormat::Gif) {
        let mut gif = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data)).ok()?;
        gif.set_limits(limits.clone()).ok()?;
        let (w, h) = gif.dimensions();
        if w <= 96 && h <= 64 {
            return Bitmap::decode(gif.into_frames());
        }
    }
    if r.format() == Some(image::ImageFormat::WebP) {
        let mut webp = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(data)).ok()?;
        webp.set_limits(limits.clone()).ok()?;
        let (w, h) = webp.dimensions();
        if w <= 96 && h <= 64 && webp.has_animation() {
            return Bitmap::decode(webp.into_frames());
        }
    }
    r.limits(limits);
    let img = r.decode().ok()?;
    let img = if img.width() > 96 || img.height() > 48 {
        img.thumbnail(96, 48)
    } else {
        img
    };
    Some(Bitmap::new(img))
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
