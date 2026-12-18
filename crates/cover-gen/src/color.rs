//! Color conversion, dominant color extraction, HSV/OKLCH utilities, and poster palettes.

use std::collections::HashMap;

use image::RgbaImage;

use crate::warp::Resample;
use crate::warp::resize_rgba;

const MACARON_FALLBACKS: [[u8; 3]; 8] = [
    [237, 159, 77],
    [186, 225, 255],
    [255, 223, 186],
    [202, 231, 200],
    [255, 182, 193],
    [221, 160, 221],
    [176, 196, 222],
    [255, 218, 185],
];

/// Linear interpolation between two RGB triples.
pub fn mix(first: [u8; 3], second: [u8; 3], ratio: f64) -> [u8; 3] {
    let r = ratio.clamp(0.0, 1.0);
    [
        (f64::from(first[0]) + (f64::from(second[0]) - f64::from(first[0])) * r).round() as u8,
        (f64::from(first[1]) + (f64::from(second[1]) - f64::from(first[1])) * r).round() as u8,
        (f64::from(first[2]) + (f64::from(second[2]) - f64::from(first[2])) * r).round() as u8,
    ]
}

/// Darken RGB color by `factor`.
fn darken(c: [u8; 3], factor: f64) -> [u8; 3] {
    [
        (f64::from(c[0]) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c[1]) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c[2]) * factor).clamp(0.0, 255.0) as u8,
    ]
}

/// Convert RGB (`0..=255`) to HSV (`0.0..=1.0`).
pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f64, f64, f64) {
    let r = f64::from(rgb[0]) / 255.0;
    let g = f64::from(rgb[1]) / 255.0;
    let b = f64::from(rgb[2]) / 255.0;
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let v = maxc;
    if (maxc - minc).abs() < 1e-12 {
        return (0.0, 0.0, v);
    }
    let s = (maxc - minc) / maxc;
    let rc = (maxc - r) / (maxc - minc);
    let gc = (maxc - g) / (maxc - minc);
    let bc = (maxc - b) / (maxc - minc);
    let mut h = if (r - maxc).abs() < 1e-12 {
        bc - gc
    } else if (g - maxc).abs() < 1e-12 {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    h = (h / 6.0).rem_euclid(1.0);
    (h, s, v)
}

/// Convert HSV (`0.0..=1.0`) to RGB (`0..=255`).
pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    if s <= 0.0 {
        let c = (v * 255.0).round() as u8;
        return [c, c, c];
    }
    let i = (h * 6.0).floor() as i32;
    let f = h * 6.0 - f64::from(i);
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn is_not_black_white_gray_near(color: [u8; 3], threshold: i32) -> bool {
    let r = i32::from(color[0]);
    let g = i32::from(color[1]);
    let b = i32::from(color[2]);
    if r.max(g).max(b) < threshold || r.min(g).min(b) > 255 - threshold {
        return false;
    }
    if (r - g).abs() < threshold && (g - b).abs() < threshold && (r - b).abs() < threshold {
        return false;
    }
    true
}

/// Extract automatic darkened macaron tint from an image (matching
/// `ColorHelper.get_background_color`).
pub fn extract_tint(image: &RgbaImage) -> [u8; 3] {
    let (w, h) = image.dimensions();
    let ratio = (150.0 / f64::from(w.max(h)).max(1.0)).min(1.0);
    let tw = ((f64::from(w) * ratio).round() as u32).max(1);
    let th = ((f64::from(h) * ratio).round() as u32).max(1);
    let thumb = resize_rgba(image, tw, th, Resample::Bilinear);

    let mut counts: HashMap<[u8; 3], usize> = HashMap::new();
    for p in thumb.pixels() {
        let rgb = [p.0[0], p.0[1], p.0[2]];
        if is_not_black_white_gray_near(rgb, 30) {
            *counts.entry(rgb).or_insert(0) += 1;
        }
    }
    let Some((&top, _)) = counts.iter().max_by_key(|&(_, &c)| c) else {
        return darken(MACARON_FALLBACKS[0], 0.85);
    };
    let (h_v, s, v) = rgb_to_hsv(top);
    let s = s.clamp(0.3, 0.6);
    let v = v.clamp(0.6, 0.9);
    let macaron = hsv_to_rgb(h_v, s, v);
    darken(macaron, 0.85)
}

#[inline]
fn to_linear(v: f64) -> f64 {
    let v = v / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn to_srgb(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Convert sRGB `[u8; 3]` to OKLab `(L, a, b)`.
pub fn oklab(rgb: [u8; 3]) -> (f64, f64, f64) {
    let r = to_linear(f64::from(rgb[0]));
    let g = to_linear(f64::from(rgb[1]));
    let b = to_linear(f64::from(rgb[2]));
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();
    (
        0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    )
}

/// Convert OKLCH `(lightness, chroma, hue_deg)` to sRGB `[u8; 3]`, clamping chroma to gamut.
pub fn oklch(lightness: f64, mut chroma: f64, hue_deg: f64) -> [u8; 3] {
    let angle = hue_deg.to_radians();
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let mut rgb = (0.0, 0.0, 0.0);
    for _ in 0..30 {
        let a = chroma * cos_a;
        let b = chroma * sin_a;
        let l_ = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m_ = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s_ = (lightness - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
        rgb = (
            4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_,
            -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_,
            -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_701_0 * s_,
        );
        if (-0.001..=1.001).contains(&rgb.0)
            && (-0.001..=1.001).contains(&rgb.1)
            && (-0.001..=1.001).contains(&rgb.2)
        {
            break;
        }
        chroma *= 0.9;
    }
    [to_srgb(rgb.0), to_srgb(rgb.1), to_srgb(rgb.2)]
}

/// Vectorized OKLCH to sRGB for an entire image of per-pixel lightness, chroma, and hue (degrees).
pub fn oklch_array(lightness: &[f32], chroma: &[f32], hue_deg: &[f32]) -> Vec<[u8; 3]> {
    let mut out = Vec::with_capacity(lightness.len());
    for i in 0..lightness.len() {
        let l = lightness[i];
        let mut c = chroma[i];
        let rad = hue_deg[i].to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let mut r = 0.0f32;
        let mut g = 0.0f32;
        let mut b = 0.0f32;
        for _ in 0..12 {
            let a_ax = c * cos_a;
            let b_ax = c * sin_a;
            let l_ = (l + 0.396_337_77 * a_ax + 0.215_803_76 * b_ax).powi(3);
            let m_ = (l - 0.105_561_35 * a_ax - 0.063_854_17 * b_ax).powi(3);
            let s_ = (l - 0.089_484_18 * a_ax - 1.291_485_5 * b_ax).powi(3);
            r = 4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_93 * s_;
            g = -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_;
            b = -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_;
            if (-0.001..=1.001).contains(&r)
                && (-0.001..=1.001).contains(&g)
                && (-0.001..=1.001).contains(&b)
            {
                break;
            }
            c *= 0.85;
        }
        out.push([
            to_srgb(f64::from(r)),
            to_srgb(f64::from(g)),
            to_srgb(f64::from(b)),
        ]);
    }
    out
}

const HUE_BINS: usize = 36;

struct HueHistogram {
    spread: [f64; HUE_BINS],
    pixels: Vec<(f64, f64, f64, usize)>,
}

fn build_hue_histogram(image: &RgbaImage) -> Option<HueHistogram> {
    let (w, h) = image.dimensions();
    let ratio = (72.0 / f64::from(w.max(h)).max(1.0)).min(1.0);
    let tw = ((f64::from(w) * ratio).round() as u32).max(1);
    let th = ((f64::from(h) * ratio).round() as u32).max(1);
    let small = resize_rgba(image, tw, th, Resample::Bilinear);

    let mut hist = [0.0f64; HUE_BINS];
    let mut pixels = Vec::with_capacity((tw * th) as usize);
    let mut weight_sum = 0.0f64;
    for p in small.pixels() {
        let (hue, sat, val) = rgb_to_hsv([p.0[0], p.0[1], p.0[2]]);
        let mut wt = sat.powf(1.4) * ((val - 0.12) / 0.45).clamp(0.0, 1.0);
        if hue < 0.11 && sat > 0.12 && sat < 0.62 && val > 0.3 {
            wt *= 0.3;
        }
        let idx = ((hue * HUE_BINS as f64) as usize) % HUE_BINS;
        hist[idx] += wt;
        weight_sum += wt;
        pixels.push((hue, sat, wt, idx));
    }

    if weight_sum < 0.035 * f64::from(tw * th) {
        return None;
    }

    let mut spread = [0.0f64; HUE_BINS];
    for (i, out) in spread.iter_mut().enumerate() {
        *out = hist[i]
            + 0.6 * (hist[(i + HUE_BINS - 1) % HUE_BINS] + hist[(i + 1) % HUE_BINS])
            + 0.25 * (hist[(i + HUE_BINS - 2) % HUE_BINS] + hist[(i + 2) % HUE_BINS]);
    }
    Some(HueHistogram { spread, pixels })
}

fn peak_mean(hist: &HueHistogram, peak: usize) -> Option<(f64, f64)> {
    let mut sin_sum = 0.0f64;
    let mut cos_sum = 0.0f64;
    let mut sat_sum = 0.0f64;
    let mut chosen_sum = 0.0f64;
    for &(hue, sat, wt, idx) in &hist.pixels {
        let dist = ((idx as isize - peak as isize + (HUE_BINS as isize) / 2)
            .rem_euclid(HUE_BINS as isize)
            - (HUE_BINS as isize) / 2)
            .abs();
        if dist <= 1 {
            let angle = hue * 2.0 * std::f64::consts::PI;
            sin_sum += wt * angle.sin();
            cos_sum += wt * angle.cos();
            sat_sum += wt * sat;
            chosen_sum += wt;
        }
    }
    if chosen_sum <= 0.0 {
        return None;
    }
    let mean = (sin_sum.atan2(cos_sum) / (2.0 * std::f64::consts::PI)).rem_euclid(1.0);
    Some((mean, sat_sum / chosen_sum.max(1e-6)))
}

/// Extract dominant `(hue, saturation)` signature (`0..1`) from a poster, downweighting skin tones.
pub fn signature(image: &RgbaImage) -> Option<(f64, f64)> {
    let hist = build_hue_histogram(image)?;
    let (best_peak, _) = hist
        .spread
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    peak_mean(&hist, best_peak)
}

/// Extract up to `limit` distinct OKLCH hue peaks `(hue_deg, sat, weight)` sorted by dominance.
pub fn hue_peaks(image: &RgbaImage, limit: usize) -> Vec<(f64, f64, f64)> {
    let Some(mut hist) = build_hue_histogram(image) else {
        return Vec::new();
    };
    let mut peaks: Vec<(f64, f64, f64)> = Vec::new();
    for _ in 0..limit {
        let Some((peak, &val)) = hist
            .spread
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
        else {
            break;
        };
        if val <= 0.0 || (!peaks.is_empty() && val < 0.22 * peaks[0].2) {
            break;
        }
        let Some((mean, sat)) = peak_mean(&hist, peak) else {
            break;
        };
        let rgb = hsv_to_rgb(mean, sat.max(0.55), 0.9);
        let (_l, a, b) = oklab(rgb);
        peaks.push((b.atan2(a).to_degrees().rem_euclid(360.0), sat, val));
        for off in -4isize..=4 {
            hist.spread[((peak as isize + off).rem_euclid(HUE_BINS as isize)) as usize] = 0.0;
        }
    }
    peaks
}
