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
    pub pixels: Vec<u8>,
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
    let mut r = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8_000_000);
    r.limits(limits);
    let img = r.decode().ok()?;
    let img = if img.width() > 96 || img.height() > 48 {
        img.thumbnail(96, 48)
    } else {
        img
    };
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut pixels = img.into_rgba8().into_raw();
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
        for j in 0..3 {
            p[j] = (p[j] as u16 * p[3] as u16 / 255) as u8;
        }
    }
    Some(Bitmap { w, h, pixels })
}
