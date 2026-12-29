//! Rasterize Unicode emoji with the Windows color font, on demand.
//! GDI still measures and draws ordinary text. No artwork is downloaded.
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;
use windows::{
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
    },
    core::{Result, w},
};

const SIDE: u32 = 72;
const LIMIT: usize = 64;

// Keep skin tones, presentation selectors and joined sequences together.
// Every run retains the original word index for selection and clipboard use.
pub fn runs(word: &str, mut emit: impl FnMut(&str, bool)) {
    let mut start = 0;
    if !word.is_ascii() {
        for (index, cluster) in word.grapheme_indices(true) {
            if cluster.is_ascii() || emojis::get(cluster).is_none() {
                continue;
            }
            if start < index {
                emit(&word[start..index], false);
            }
            emit(cluster, true);
            start = index + cluster.len();
        }
    }
    if start < word.len() {
        emit(&word[start..], false);
    }
}

// Ask DirectWrite for glyph coverage without decoding an image per entry.
pub(super) fn supported() -> impl Iterator<Item = &'static emojis::Emoji> {
    let font = unsafe { system_font() };
    emojis::iter().filter(move |e| {
        font.as_ref().is_none_or(|font| {
            e.as_str().chars().all(|ch| {
                matches!(ch, '\u{fe0f}' | '\u{200d}' | '\u{e0020}'..='\u{e007f}')
                    || unsafe { font.HasCharacter(ch as u32) }.is_ok_and(|has| has.as_bool())
            })
        })
    })
}

unsafe fn system_font() -> Option<IDWriteFont> {
    let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
    let mut fonts = None;
    factory.GetSystemFontCollection(&mut fonts, false).ok()?;
    let fonts = fonts?;
    let mut index = 0;
    let mut found = Default::default();
    fonts
        .FindFamilyName(w!("Segoe UI Emoji"), &mut index, &mut found)
        .ok()?;
    if !found.as_bool() {
        return None;
    }
    fonts
        .GetFontFamily(index)
        .ok()?
        .GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )
        .ok()
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Renderer {
    bitmap: IWICBitmap,
    target: ID2D1RenderTarget,
    format: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
    _apartment: Apartment,
}

impl Renderer {
    unsafe fn new() -> Result<Self> {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let apartment = Apartment;
        let imaging: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = imaging.CreateBitmap(
            SIDE,
            SIDE,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = factory.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        let brush = target.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            },
            None,
        )?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = write.CreateTextFormat(
            w!("Segoe UI Emoji"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            60.,
            w!("en-US"),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(Self {
            bitmap,
            target,
            format,
            brush,
            _apartment: apartment,
        })
    }
    unsafe fn render(&self, cluster: &str, size: u32) -> Option<Vec<u8>> {
        let units: Vec<_> = cluster.encode_utf16().collect();
        self.target.BeginDraw();
        self.target.Clear(None);
        self.target.DrawText(
            &units,
            &self.format,
            &D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: SIDE as f32,
                bottom: SIDE as f32,
            },
            &self.brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        self.target.EndDraw(None, None).ok()?;
        let mut pixels = vec![0; (SIDE * SIDE * 4) as usize];
        self.bitmap
            .CopyPixels(std::ptr::null(), SIDE * 4, &mut pixels)
            .ok()?;
        if !pixels.chunks_exact(4).any(|p| p[0] != p[2] || p[0] != p[1]) {
            return None;
        }
        let source = image::RgbaImage::from_raw(SIDE, SIDE, pixels)?;
        let mut scaled =
            image::imageops::resize(&source, size, size, image::imageops::FilterType::CatmullRom);
        // AlphaBlend requires premultiplied BGRA even at antialiased edges.
        for p in scaled.pixels_mut() {
            let alpha = p[3];
            for c in &mut p.0[..3] {
                *c = (*c).min(alpha);
            }
        }
        Some(scaled.into_raw())
    }
}

#[derive(Default)]
pub struct Cache {
    renderer: std::cell::OnceCell<Option<Renderer>>,
    entries: VecDeque<(String, u32, Option<Vec<u8>>)>,
}

impl Cache {
    pub(super) unsafe fn get(&mut self, cluster: &str, size: u32) -> Option<&[u8]> {
        // Chat and the picker draw at different sizes in the same frame.
        let index = if let Some(i) = self
            .entries
            .iter()
            .position(|(s, n, _)| *n == size && s == cluster)
        {
            i
        } else {
            let renderer = self
                .renderer
                .get_or_init(|| Renderer::new().ok())
                .as_ref()?;
            if self.entries.len() >= LIMIT {
                self.entries.pop_front();
            }
            self.entries
                .push_back((cluster.into(), size, renderer.render(cluster, size)));
            self.entries.len() - 1
        };
        self.entries[index].2.as_deref()
    }

    pub unsafe fn draw(
        &mut self,
        dc: super::HDC,
        cluster: &str,
        x: i32,
        y: i32,
        size: i32,
    ) -> bool {
        let Some(pixels) = self.get(cluster, size as u32) else {
            return false;
        };
        super::blend_pixels(dc, pixels, (size, size), x, y, size, size);
        true
    }
}

#[test]
fn color_crying_face() {
    let mut cache = Cache::default();
    let pixels = unsafe { cache.get("😭", 40) }.expect("color emoji");
    assert!(
        pixels
            .chunks_exact(4)
            .any(|p| p[2] > 200 && p[1] > 130 && p[0] < 130)
    );
    assert!(pixels.chunks_exact(4).any(|p| p[0] > 180 && p[2] < 110));
}

#[test]
fn emoji_sequences_stay_together() {
    let mut parts = Vec::new();
    runs("hi😭😭👍🏽👩‍💻!", |s, e| {
        parts.push((s.to_owned(), e))
    });
    assert_eq!(
        parts
            .iter()
            .map(|(s, e)| (s.as_str(), *e))
            .collect::<Vec<_>>(),
        [
            ("hi", false),
            ("😭", true),
            ("😭", true),
            ("👍🏽", true),
            ("👩‍💻", true),
            ("!", false)
        ]
    );
}
