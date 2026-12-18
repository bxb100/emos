//! Styles 9–12 (`百叶`, `对开`, `月洞`, `展墙`) and shared poster-series palette/grain helpers.

mod diptych;
mod hanging;
mod lenticular;
mod moon_gate;

use anyhow::Result;
use anyhow::bail;
use image::GrayImage;
use image::Rgba;
use image::RgbaImage;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;

use super::Cover;
use super::CoverContext;
use super::clamp01;
use crate::canvas::Canvas2d;
use crate::color::hsv_to_rgb;
use crate::color::oklab;
use crate::color::oklch;
use crate::color::rgb_to_hsv;
use crate::filter::gaussian_blur_luma;
use crate::gfx::alpha_bbox;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::get_alpha;
use crate::gfx::paste_luma;
use crate::gfx::put_alpha;
use crate::gfx::rgba_new;
use crate::gfx::scale_luma;
use crate::text::layout::TitleLayout;
use crate::text::layout::TitlePart;
use crate::warp::Resample;
use crate::warp::resize_luma;

pub fn build(index: u8, ctx: CoverContext) -> Result<Box<dyn Cover>> {
    match index {
        9 => Ok(Box::new(lenticular::Lenticular::new(ctx))),
        10 => Ok(Box::new(diptych::Diptych::new(ctx))),
        11 => Ok(Box::new(moon_gate::MoonGate::new(ctx))),
        12 => Ok(Box::new(hanging::Hanging::new(ctx))),
        _ => bail!("Unknown poster style index: {index}"),
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub block: [u8; 3],
    pub hue: f64,
    pub vivid: f64,
}

impl Palette {
    pub fn tone(&self, lightness: f64, chroma: f64, shift: f64) -> [u8; 3] {
        let mut hue = (self.hue + shift).rem_euclid(360.0);
        if lightness < 0.6 {
            hue = settled_hue(hue);
        }
        oklch(lightness, chroma * self.vivid, hue)
    }
}

pub fn settled_hue(hue: f64) -> f64 {
    if (72.0..100.0).contains(&hue) {
        46.0
    } else if (100.0..142.0).contains(&hue) {
        152.0
    } else {
        hue
    }
}

pub fn palette_at(hue: f64, vivid: f64) -> Palette {
    let dark = settled_hue(hue);
    Palette {
        block: oklch(0.40, 0.12 * vivid, dark),
        hue,
        vivid,
    }
}

pub fn palette_from(hue_sat: Option<(f64, f64)>) -> Palette {
    let (hue, vivid) = match hue_sat {
        None => (255.0, 0.7),
        Some((hsv_h, sat)) => {
            let rgb = hsv_to_rgb(hsv_h, sat.max(0.55), 0.9);
            let (_l, a, b) = oklab(rgb);
            let h = b.atan2(a).to_degrees().rem_euclid(360.0);
            let v = clamp01((sat - 0.12) / 0.5).clamp(0.4, 1.0);
            (h, v)
        }
    };
    palette_at(hue, vivid)
}

#[inline]
pub fn hue_distance(a: f64, b: f64) -> f64 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

/// Compute per-poster OKLCH palettes with at least 55° hue separation between neighbors.
pub fn compute_palettes(ctx: &CoverContext) -> Vec<Palette> {
    if let Some(acc) = ctx.accent() {
        let (h, s, _) = rgb_to_hsv(acc);
        return vec![palette_from(Some((h, s))); ctx.count];
    }
    let signatures: Vec<Option<(f64, f64)>> = (0..ctx.count)
        .map(|i| ctx.picture(i).pick(2.0 / 3.0, false).color_signature())
        .collect();
    let initial: Vec<Palette> = signatures.iter().copied().map(palette_from).collect();
    let mut hues: Vec<f64> = initial.iter().map(|p| p.hue).collect();
    let choices = [255.0, 15.0, 165.0, 300.0, 55.0];

    for (i, sig) in signatures.iter().enumerate() {
        if sig.is_none() {
            let neighbors: Vec<f64> = if ctx.count > 1 {
                vec![
                    hues[(i + ctx.count - 1) % ctx.count],
                    hues[(i + 1) % ctx.count],
                ]
            } else {
                Vec::new()
            };
            hues[i] = *choices
                .iter()
                .max_by(|&&ha, &&hb| {
                    let da = neighbors
                        .iter()
                        .map(|&n| hue_distance(ha, n))
                        .fold(180.0, f64::min);
                    let db = neighbors
                        .iter()
                        .map(|&n| hue_distance(hb, n))
                        .fold(180.0, f64::min);
                    da.total_cmp(&db)
                })
                .unwrap_or(&255.0);
        }
    }

    for i in 1..ctx.count {
        let prev = hues[i - 1];
        if hue_distance(hues[i], prev) < 55.0 {
            let diff = (hues[i] - prev + 180.0).rem_euclid(360.0) - 180.0;
            let dir = if diff >= 0.0 { 1.0 } else { -1.0 };
            hues[i] = (prev + dir * 55.0).rem_euclid(360.0);
        }
    }
    if ctx.count >= 3 && hue_distance(hues[ctx.count - 1], hues[0]) < 55.0 {
        let prev = hues[ctx.count - 2];
        let first = hues[0];
        let orig = hues[ctx.count - 1];
        let candidates = [
            (prev - 55.0).rem_euclid(360.0),
            (prev + 55.0).rem_euclid(360.0),
            (first - 55.0).rem_euclid(360.0),
            (first + 55.0).rem_euclid(360.0),
        ];
        if let Some(&best) = candidates
            .iter()
            .filter(|&&h| {
                hue_distance(h, prev) >= 55.0 - 1e-8 && hue_distance(h, first) >= 55.0 - 1e-8
            })
            .min_by(|&&a, &&b| hue_distance(a, orig).total_cmp(&hue_distance(b, orig)))
        {
            hues[ctx.count - 1] = best;
        }
    }

    hues.iter()
        .zip(initial.iter())
        .zip(signatures.iter())
        .map(|((&h, p), sig)| {
            let vivid = if sig.is_none() {
                p.vivid.max(0.6)
            } else {
                p.vivid
            };
            palette_at(h, vivid)
        })
        .collect()
}

/// Render poster into `(w, h)` preserving full vertical poster over `paper` background.
pub fn poster_image(
    ctx: &CoverContext,
    index: usize,
    size: (u32, u32),
    paper: [u8; 3],
) -> RgbaImage {
    let w = size.0.max(1);
    let h = size.1.max(1);
    let src = ctx.picture(index).pick(2.0 / 3.0, false);
    if src.aspect >= 0.9 {
        return ctx.fit(index, (w, h), 0.5, false);
    }
    src.fit_contained((w, h), paper)
}

pub fn poster_aspect(ctx: &CoverContext, index: usize) -> f64 {
    let asp = ctx.picture(index).pick(2.0 / 3.0, false).aspect;
    if asp < 0.9 { asp } else { 2.0 / 3.0 }
}

pub fn poster_size(ctx: &CoverContext, index: usize, height: f64, max_width: f64) -> (u32, u32) {
    let asp = poster_aspect(ctx, index);
    let w = max_width.min(height * asp);
    ((w.round() as u32).max(1), ((w / asp).round() as u32).max(1))
}

pub fn bounded_layout(ctx: &CoverContext, width: f64, height: f64, part: TitlePart) -> TitleLayout {
    let mut layout = ctx.layout(width, part, 1.0);
    let mut factor = 1.0f32;
    while f64::from(layout.height) > height && factor > 0.05 {
        factor *= 0.9;
        layout = ctx.layout(width, part, factor);
    }
    layout
}

pub fn put_poster(
    canvas: &mut RgbaImage,
    poster: &RgbaImage,
    x_pos: f64,
    y_pos: f64,
    blur: f32,
    alpha: f64,
    offset: f64,
) {
    let mut mask = GrayImage::new(canvas.width(), canvas.height());
    let pa = get_alpha(poster);
    paste_luma(
        &mut mask,
        &pa,
        x_pos.round() as i64,
        (y_pos + offset).round() as i64,
    );
    let blurred = gaussian_blur_luma(&mask, blur.max(0.1));
    let scaled = scale_luma(&blurred, alpha);
    let mut shadow = rgba_new(canvas.width(), canvas.height());
    put_alpha(&mut shadow, &scaled);
    alpha_composite(canvas, &shadow);
    composite_at(canvas, poster, x_pos, y_pos);
}

pub fn beat(phase: f64, count: usize, seconds: f64) -> (usize, f64) {
    let count = count.max(1);
    let hold = clamp01(1.0 - seconds * count as f64 / 12.0).clamp(0.1, 0.9);
    let position = phase.rem_euclid(1.0) * count as f64;
    let current = (position.floor() as usize) % count;
    let local = position - position.floor();
    let prog = if local > hold {
        (local - hold) / (1.0 - hold)
    } else {
        0.0
    };
    (current, prog)
}

pub fn calm_mask(
    size: (u32, u32),
    boxes: &[(f64, f64, f64, f64)],
    pad: f64,
    blur: f32,
) -> Vec<f32> {
    if boxes.is_empty() {
        return vec![0.0; (size.0 * size.1) as usize];
    }
    let mut canvas = Canvas2d::new(size.0, size.1);
    for &(l, t, r, b) in boxes {
        canvas.fill_rect(
            (l - pad) as f32,
            (t - pad) as f32,
            (r - l + 2.0 * pad) as f32,
            (b - t + 2.0 * pad) as f32,
            [255, 255, 255, 255],
        );
    }
    let mask = gaussian_blur_luma(&canvas.into_alpha(), blur.max(0.5));
    mask.as_raw()
        .iter()
        .map(|&v| f32::from(v) / 255.0)
        .collect()
}

pub fn gradient_fill(alpha: &GrayImage, left: [u8; 3], right: [u8; 3]) -> RgbaImage {
    let (w, h) = alpha.dimensions();
    let mut out = rgba_new(w, h);
    let wm1 = (w.saturating_sub(1)).max(1) as f64;
    for x in 0..w {
        let t = f64::from(x) / wm1;
        let r = (f64::from(left[0]) + (f64::from(right[0]) - f64::from(left[0])) * t).round() as u8;
        let g = (f64::from(left[1]) + (f64::from(right[1]) - f64::from(left[1])) * t).round() as u8;
        let b = (f64::from(left[2]) + (f64::from(right[2]) - f64::from(left[2])) * t).round() as u8;
        for y in 0..h {
            let a = alpha.get_pixel(x, y).0[0];
            out.put_pixel(x, y, Rgba([r, g, b, a]));
        }
    }
    out
}

pub fn ink(layer: &RgbaImage) -> Option<(RgbaImage, i32, i32)> {
    let (x0, y0, x1, y1) = alpha_bbox(layer)?;
    Some((crop_rgba(layer, x0, y0, x1, y1), x0 as i32, y0 as i32))
}

/// 2-octave seeded paper/plaster grain field in `[-1, 1]`.
pub fn wall_tooth(size: (u32, u32), seed: u64, coarse: f32, fine: f32) -> Vec<f32> {
    let w = (size.0 / 4).max(8);
    let h = (size.1 / 4).max(8);
    let mut rng = SmallRng::seed_from_u64(seed);
    let sample_norm = |rng: &mut SmallRng| -> f32 {
        // Box-Muller transform for standard normal samples.
        let u1 = rng.random::<f32>().max(1e-6);
        let u2 = rng.random::<f32>();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
    };

    let mut field = vec![0.0f32; (w * h) as usize];
    for v in &mut field {
        *v = sample_norm(&mut rng) * fine;
    }

    let sw = (w / 10).max(2);
    let sh = (h / 10).max(2);
    let mut small = vec![0.0f32; (sw * sh) as usize];
    let mut smin = f32::INFINITY;
    let mut smax = f32::NEG_INFINITY;
    for v in &mut small {
        let n = sample_norm(&mut rng);
        smin = smin.min(n);
        smax = smax.max(n);
        *v = n;
    }
    let span = (smax - smin).max(1e-6);
    let small_u8: Vec<u8> = small
        .iter()
        .map(|&v| (((v - smin) / span) * 255.0).clamp(0.0, 255.0) as u8)
        .collect();
    let small_gray = GrayImage::from_raw(sw, sh, small_u8).expect("small gray matches");
    let broad_gray = resize_luma(&small_gray, w, h, Resample::Bicubic);

    let mut combined_u8 = Vec::with_capacity((w * h) as usize);
    for (f, b) in field.iter().zip(broad_gray.as_raw().iter()) {
        let broad = f32::from(*b) / 255.0 - 0.5;
        let v = (f + broad * coarse).clamp(-1.0, 1.0);
        combined_u8.push(((v + 1.0) * 127.5).clamp(0.0, 255.0) as u8);
    }
    let field_gray = GrayImage::from_raw(w, h, combined_u8).expect("field gray matches");
    let full = resize_luma(&field_gray, size.0, size.1, Resample::Bilinear);
    full.as_raw()
        .iter()
        .map(|&v| f32::from(v) / 127.5 - 1.0)
        .collect()
}

pub fn apply_grain(canvas: &mut RgbaImage, field: &[f32], pos_amount: f32, neg_amount: f32) {
    let w = canvas.width();
    let h = canvas.height();
    let mut pos_alpha = vec![0.0f32; (w * h) as usize];
    let mut neg_alpha = vec![0.0f32; (w * h) as usize];
    for (i, &f) in field.iter().enumerate() {
        if f >= 0.0 {
            pos_alpha[i] = (f * pos_amount).clamp(0.0, 1.0);
        } else {
            neg_alpha[i] = ((-f) * neg_amount).clamp(0.0, 1.0);
        }
    }
    let pos_layer = crate::gfx::rgba_from_alpha([255, 255, 255], &pos_alpha, w, h);
    let neg_layer = crate::gfx::rgba_from_alpha([0, 0, 0], &neg_alpha, w, h);
    alpha_composite(canvas, &pos_layer);
    alpha_composite(canvas, &neg_layer);
}
