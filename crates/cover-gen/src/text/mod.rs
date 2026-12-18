//! Font asset resolution, caching, shaping, and glyph rasterization via `swash`.

pub mod layout;

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use image::GrayImage;
use image::RgbaImage;
use swash::CacheKey;
use swash::FontRef;
use swash::scale::Render;
use swash::scale::ScaleContext;
use swash::scale::Source;
use swash::scale::StrikeWith;
use swash::shape::ShapeContext;
use swash::zeno::Format;

use crate::catalog::StyleInfo;
use crate::catalog::TypeSpec;

const FONT_FILES: &[(&str, &str)] = &[
    ("glowbold", "glowbold.otf"),
    ("glowheavy", "glowheavy.otf"),
    ("serifblack", "serifblack.otf"),
    ("smiley", "smiley.ttf"),
    ("interbold", "interbold.ttf"),
    ("interblack", "interblack.ttf"),
    ("intersemi", "intersemi.ttf"),
    ("dmserif", "dmserif.ttf"),
];

const FONT_FALLBACKS: &[(&str, &str)] = &[
    ("glowbold", "smiley"),
    ("glowheavy", "smiley"),
    ("serifblack", "smiley"),
    ("interbold", "intersemi"),
    ("interblack", "intersemi"),
    ("intersemi", "intersemi"),
    ("dmserif", "intersemi"),
];

const WIDEST_FONT: &str = "glowbold";

/// Loaded font bytes paired with a stable `swash::CacheKey`.
#[derive(Clone)]
pub struct FontData {
    bytes: Arc<Vec<u8>>,
    key: CacheKey,
}

impl FontData {
    pub fn as_ref(&self) -> FontRef<'_> {
        let mut font = FontRef::from_index(&self.bytes, 0).expect("validated font bytes");
        font.key = self.key;
        font
    }
}

static FONT_CACHE: OnceLock<Mutex<HashMap<PathBuf, FontData>>> = OnceLock::new();

/// Resolve the runtime `assets/` directory containing `fonts/` and `cascades/`.
pub fn resolve_assets_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        if dir.is_dir() {
            return Ok(dir.to_path_buf());
        }
        bail!("Assets directory does not exist: {}", dir.display());
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("crates/cover-gen/assets"));
        candidates.push(cwd.join("assets"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        candidates.push(parent.join("assets"));
        candidates.push(parent.join("crates/cover-gen/assets"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"));

    for candidate in &candidates {
        if candidate.join("fonts").is_dir() && candidate.join("cascades").is_dir() {
            return Ok(candidate.clone());
        }
    }
    bail!(
        "Unable to locate cover-gen assets directory (fonts/ & cascades/); pass --assets-dir explicitly"
    );
}

/// Load and validate a font file from disk (cached per path).
pub fn load_font_file(path: &Path) -> Result<FontData> {
    let canonical = path.to_path_buf();
    let cache = FONT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(found) = guard.get(&canonical)
    {
        return Ok(found.clone());
    }

    let bytes =
        fs::read(path).with_context(|| format!("failed to read font file {}", path.display()))?;
    let parsed = FontRef::from_index(&bytes, 0)
        .with_context(|| format!("invalid font file {}", path.display()))?;
    let data = FontData {
        key: parsed.key,
        bytes: Arc::new(bytes),
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(canonical, data.clone());
    }
    Ok(data)
}

fn font_filename(name: &str) -> Option<&'static str> {
    FONT_FILES
        .iter()
        .find(|&&(k, _)| k == name)
        .map(|&(_, file)| file)
}

fn font_fallback(name: &str) -> Option<&'static str> {
    FONT_FALLBACKS
        .iter()
        .find(|&&(k, _)| k == name)
        .map(|&(_, fb)| fb)
}

/// Resolve a named preset font path under `<assets>/fonts`, falling back if missing.
pub fn preset_font_path(assets_dir: &Path, name: &str) -> Option<PathBuf> {
    let fonts_dir = assets_dir.join("fonts");
    let file = font_filename(name)?;
    let path = fonts_dir.join(file);
    if path.is_file() {
        return Some(path);
    }
    let fb_name = font_fallback(name)?;
    let fb_file = font_filename(fb_name)?;
    let fb_path = fonts_dir.join(fb_file);
    fb_path.is_file().then_some(fb_path)
}

/// Check whether `text` contains any CJK ideographs or punctuation (`>= U+2E80`).
pub fn is_cjk_text(text: &str) -> bool {
    text.chars().any(|c| c as u32 >= 0x2E80)
}

/// Check whether a font supports the CJK characters of `text` (first 16 CJK chars).
pub fn font_supports_text(font: &FontData, text: &str) -> bool {
    let charmap = font.as_ref().charmap();
    text.chars()
        .filter(|&c| c as u32 >= 0x2E80)
        .take(16)
        .all(|c| charmap.map(c) != 0)
}

/// Resolve `(main_font, sub_font)` for a cover title and style spec.
pub fn title_fonts(
    assets_dir: &Path,
    main_text: &str,
    spec: &TypeSpec,
    zh_font: Option<&Path>,
    en_font: Option<&Path>,
) -> Result<(FontData, FontData)> {
    let sub_path = match en_font {
        Some(p) => p.to_path_buf(),
        None => preset_font_path(assets_dir, spec.sub_font)
            .with_context(|| format!("missing preset sub font {}", spec.sub_font))?,
    };
    let main_name = if is_cjk_text(main_text) {
        spec.main_font
    } else {
        spec.main_font_latin
    };
    let main_path = match zh_font {
        Some(p) => p.to_path_buf(),
        None => preset_font_path(assets_dir, main_name)
            .with_context(|| format!("missing preset main font {main_name}"))?,
    };

    let sub_font = load_font_file(&sub_path)?;
    let mut main_font = load_font_file(&main_path)?;

    if !font_supports_text(&main_font, main_text) {
        let mut candidates: Vec<FontData> = vec![sub_font.clone()];
        if let Some(p) = preset_font_path(assets_dir, spec.main_font)
            && let Ok(f) = load_font_file(&p)
        {
            candidates.push(f);
        }
        if let Some(p) = preset_font_path(assets_dir, WIDEST_FONT)
            && let Ok(f) = load_font_file(&p)
        {
            candidates.push(f);
        }
        if let Some(chosen) = candidates
            .into_iter()
            .find(|c| font_supports_text(c, main_text))
        {
            main_font = chosen;
        }
    }

    Ok((main_font, sub_font))
}

/// Resolve the optional display font of a style (e.g. `404` uses `interblack`).
pub fn display_font(assets_dir: &Path, info: &StyleInfo) -> Result<Option<FontData>> {
    let Some(name) = info.display else {
        return Ok(None);
    };
    let path = preset_font_path(assets_dir, name)
        .with_context(|| format!("missing display font {name}"))?;
    Ok(Some(load_font_file(&path)?))
}

/// Compute per-character advances (including kerning + tracking) for `text`.
pub fn char_advances(font: &FontData, size: f32, text: &str, tracking: f32) -> Vec<f32> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let font_ref = font.as_ref();
    let metrics = font_ref.glyph_metrics(&[]).scale(size);
    let charmap = font_ref.charmap();
    let mut shape_ctx = ShapeContext::new();

    let mut advances = Vec::with_capacity(chars.len());
    for (idx, &ch) in chars.iter().enumerate() {
        let gid = charmap.map(ch);
        let mut adv = metrics.advance_width(gid) + tracking;
        if idx + 1 < chars.len() {
            let next_ch = chars[idx + 1];
            let next_gid = charmap.map(next_ch);
            let pair_sum = metrics.advance_width(gid) + metrics.advance_width(next_gid);
            let mut shaped_pair = 0.0f32;
            let mut shaper = shape_ctx.builder(font_ref).size(size).build();
            let mut buf = [0u8; 8];
            let s1 = ch.encode_utf8(&mut buf[..4]);
            shaper.add_str(s1);
            let s2 = next_ch.encode_utf8(&mut buf[4..]);
            shaper.add_str(s2);
            shaper.shape_with(|cluster| {
                for g in cluster.glyphs {
                    shaped_pair += g.advance;
                }
            });
            if shaped_pair > 0.0 {
                adv += shaped_pair - pair_sum;
            }
        }
        advances.push(adv);
    }
    advances
}

/// Total tracked width of `text` (advance sum minus trailing tracking).
pub fn tracked_width(font: &FontData, size: f32, text: &str, tracking: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let advs = char_advances(font, size, text, tracking);
    advs.iter().sum::<f32>() - tracking
}

/// Rendered glyph ink bounds relative to the baseline origin `(0, 0)`.
#[derive(Debug, Clone, Copy)]
pub struct InkBounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Measure tight rasterized ink bounds of a single character at `size` relative to `(pen_x=0,
/// baseline=0)`.
pub fn glyph_ink_bounds(font: &FontData, size: f32, ch: char) -> Option<InkBounds> {
    let font_ref = font.as_ref();
    let gid = font_ref.charmap().map(ch);
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font_ref).size(size).hint(true).build();
    let mut glyph_img = swash::scale::image::Image::new();
    if !Render::new(&[
        Source::Outline,
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Bitmap(StrikeWith::BestFit),
    ])
    .format(Format::Alpha)
    .render_into(&mut scaler, gid, &mut glyph_img)
    {
        return None;
    }
    let w = glyph_img.placement.width;
    let h = glyph_img.placement.height;
    if w == 0 || h == 0 {
        return None;
    }
    // Find tight non-zero alpha bounds inside the rasterized glyph bitmap.
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any = false;
    for gy in 0..h {
        let row = (gy as usize) * (w as usize);
        for gx in 0..w {
            if glyph_img.data[row + gx as usize] > 0 {
                any = true;
                min_x = min_x.min(gx);
                min_y = min_y.min(gy);
                max_x = max_x.max(gx + 1);
                max_y = max_y.max(gy + 1);
            }
        }
    }
    if !any {
        return None;
    }
    let pl = glyph_img.placement.left as f32;
    let pt = glyph_img.placement.top as f32;
    Some(InkBounds {
        left: pl + min_x as f32,
        top: -pt + min_y as f32,
        right: pl + max_x as f32,
        bottom: -pt + max_y as f32,
    })
}

/// Measure tight vertical ink bounds `(top_rel_baseline, bottom_rel_baseline)` for `text`.
pub fn text_vertical_ink(font: &FontData, size: f32, text: &str) -> (f32, f32) {
    let mut min_top = 0.0f32;
    let mut max_bottom = 0.0f32;
    let mut any = false;
    for ch in text.chars() {
        if let Some(b) = glyph_ink_bounds(font, size, ch) {
            if !any {
                min_top = b.top;
                max_bottom = b.bottom;
                any = true;
            } else {
                min_top = min_top.min(b.top);
                max_bottom = max_bottom.max(b.bottom);
            }
        }
    }
    if any {
        (min_top, max_bottom)
    } else {
        (-size * 0.75, size * 0.2)
    }
}

/// Draw tracked text onto an `RgbaImage` at `(pen_x, baseline_y)` using Porter-Duff SourceOver.
pub fn draw_text_rgba(
    dst: &mut RgbaImage,
    font: &FontData,
    size: f32,
    text: &str,
    pen_x: f32,
    baseline_y: f32,
    tracking: f32,
    color: [u8; 4],
) {
    let font_ref = font.as_ref();
    let charmap = font_ref.charmap();
    let advances = char_advances(font, size, text, tracking);
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font_ref).size(size).hint(true).build();
    let mut glyph_img = swash::scale::image::Image::new();

    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let mut cursor_x = pen_x;
    let base_y = baseline_y.round() as i32;

    for (ch, adv) in text.chars().zip(advances) {
        let gid = charmap.map(ch);
        glyph_img.clear();
        if Render::new(&[
            Source::Outline,
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Bitmap(StrikeWith::BestFit),
        ])
        .format(Format::Alpha)
        .render_into(&mut scaler, gid, &mut glyph_img)
        {
            let gw = glyph_img.placement.width as i32;
            let gh = glyph_img.placement.height as i32;
            let gx0 = cursor_x.round() as i32 + glyph_img.placement.left;
            let gy0 = base_y - glyph_img.placement.top;

            for ly in 0..gh {
                let dy = gy0 + ly;
                if dy < 0 || dy >= dh {
                    continue;
                }
                let row = (ly as usize) * (gw as usize);
                for lx in 0..gw {
                    let dx = gx0 + lx;
                    if dx < 0 || dx >= dw {
                        continue;
                    }
                    let cov = glyph_img.data[row + lx as usize];
                    if cov == 0 {
                        continue;
                    }
                    let sa = (f32::from(cov) / 255.0) * (f32::from(color[3]) / 255.0);
                    let px = dst.get_pixel_mut(dx as u32, dy as u32);
                    let da = f32::from(px.0[3]) / 255.0;
                    let out_a = sa + da * (1.0 - sa);
                    if out_a <= 1e-6 {
                        continue;
                    }
                    let inv = 1.0 / out_a;
                    let da_term = da * (1.0 - sa);
                    for c in 0..3 {
                        let out_c = (f32::from(color[c]) * sa + f32::from(px.0[c]) * da_term) * inv;
                        px.0[c] = out_c.round().clamp(0.0, 255.0) as u8;
                    }
                    px.0[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        cursor_x += adv;
    }
}

/// Draw tracked text onto a grayscale mask (`GrayImage`) taking `max(existing, glyph * fill)`.
pub fn draw_text_luma(
    dst: &mut GrayImage,
    font: &FontData,
    size: f32,
    text: &str,
    pen_x: f32,
    baseline_y: f32,
    tracking: f32,
    fill: u8,
) {
    let font_ref = font.as_ref();
    let charmap = font_ref.charmap();
    let advances = char_advances(font, size, text, tracking);
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font_ref).size(size).hint(true).build();
    let mut glyph_img = swash::scale::image::Image::new();

    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let mut cursor_x = pen_x;
    let base_y = baseline_y.round() as i32;

    for (ch, adv) in text.chars().zip(advances) {
        let gid = charmap.map(ch);
        glyph_img.clear();
        if Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .render_into(&mut scaler, gid, &mut glyph_img)
        {
            let gw = glyph_img.placement.width as i32;
            let gh = glyph_img.placement.height as i32;
            let gx0 = cursor_x.round() as i32 + glyph_img.placement.left;
            let gy0 = base_y - glyph_img.placement.top;

            for ly in 0..gh {
                let dy = gy0 + ly;
                if dy < 0 || dy >= dh {
                    continue;
                }
                let row = (ly as usize) * (gw as usize);
                for lx in 0..gw {
                    let dx = gx0 + lx;
                    if dx < 0 || dx >= dw {
                        continue;
                    }
                    let cov = glyph_img.data[row + lx as usize];
                    if cov == 0 {
                        continue;
                    }
                    let val = ((u16::from(cov) * u16::from(fill) + 127) / 255) as u8;
                    let px = dst.get_pixel_mut(dx as u32, dy as u32);
                    if val > px.0[0] {
                        px.0[0] = val;
                    }
                }
            }
        }
        cursor_x += adv;
    }
}
