//! Image filters: separable Gaussian blur, tone/contrast adjustments, and directional streak blur.

use image::GrayImage;
use image::RgbaImage;

fn gaussian_kernel(sigma: f32) -> (Vec<f32>, usize) {
    let radius = (sigma * 2.5).ceil().max(1.0) as usize;
    let mut weights = vec![0.0f32; radius * 2 + 1];
    let denom = 2.0 * sigma * sigma;
    let mut sum = 0.0f32;
    for (idx, w) in weights.iter_mut().enumerate() {
        let d = idx as isize - radius as isize;
        let v = (-(d * d) as f32 / denom).exp();
        *w = v;
        sum += v;
    }
    let inv = 1.0 / sum;
    for w in &mut weights {
        *w *= inv;
    }
    (weights, radius)
}

/// Fast separable Gaussian blur for a single-channel `GrayImage`.
pub fn gaussian_blur_luma(img: &GrayImage, sigma: f32) -> GrayImage {
    if sigma <= 0.1 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let wi = w as isize;
    let hi = h as isize;
    let (kernel, radius) = gaussian_kernel(sigma);
    let r = radius as isize;
    let src = img.as_raw();
    let mut horiz = vec![0.0f32; src.len()];

    for y in 0..hi {
        let row = (y as usize) * (w as usize);
        for x in 0..wi {
            let mut acc = 0.0f32;
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sx = (x + k_idx as isize - r).clamp(0, wi - 1) as usize;
                acc += f32::from(src[row + sx]) * kw;
            }
            horiz[row + x as usize] = acc;
        }
    }

    let mut out = vec![0u8; src.len()];
    for y in 0..hi {
        let row = (y as usize) * (w as usize);
        for x in 0..wi {
            let xu = x as usize;
            let mut acc = 0.0f32;
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sy = (y + k_idx as isize - r).clamp(0, hi - 1) as usize;
                acc += horiz[sy * (w as usize) + xu] * kw;
            }
            out[row + xu] = acc.round().clamp(0.0, 255.0) as u8;
        }
    }
    GrayImage::from_raw(w, h, out).expect("luma size matches")
}

/// Fast separable Gaussian blur for `RgbaImage` (uses premultiplied alpha when transparent).
pub fn gaussian_blur_rgba(img: &RgbaImage, sigma: f32) -> RgbaImage {
    if sigma <= 0.1 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let wi = w as isize;
    let hi = h as isize;
    let (kernel, radius) = gaussian_kernel(sigma);
    let r = radius as isize;
    let src = img.as_raw();
    let has_alpha = src.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    let mut horiz = vec![0.0f32; src.len()];

    for y in 0..hi {
        let row = (y as usize) * (w as usize) * 4;
        for x in 0..wi {
            let mut acc = [0.0f32; 4];
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sx = (x + k_idx as isize - r).clamp(0, wi - 1) as usize;
                let idx = row + sx * 4;
                if has_alpha {
                    let a = f32::from(src[idx + 3]) / 255.0;
                    acc[0] += f32::from(src[idx]) * a * kw;
                    acc[1] += f32::from(src[idx + 1]) * a * kw;
                    acc[2] += f32::from(src[idx + 2]) * a * kw;
                    acc[3] += f32::from(src[idx + 3]) * kw;
                } else {
                    acc[0] += f32::from(src[idx]) * kw;
                    acc[1] += f32::from(src[idx + 1]) * kw;
                    acc[2] += f32::from(src[idx + 2]) * kw;
                    acc[3] = 255.0;
                }
            }
            let dst = row + (x as usize) * 4;
            horiz[dst..dst + 4].copy_from_slice(&acc);
        }
    }

    let mut out = vec![0u8; src.len()];
    for y in 0..hi {
        let row = (y as usize) * (w as usize) * 4;
        for x in 0..wi {
            let mut acc = [0.0f32; 4];
            let xu = (x as usize) * 4;
            for (k_idx, &kw) in kernel.iter().enumerate() {
                let sy = (y + k_idx as isize - r).clamp(0, hi - 1) as usize;
                let idx = sy * (w as usize) * 4 + xu;
                acc[0] += horiz[idx] * kw;
                acc[1] += horiz[idx + 1] * kw;
                acc[2] += horiz[idx + 2] * kw;
                acc[3] += horiz[idx + 3] * kw;
            }
            let dst = row + xu;
            if has_alpha {
                let a_norm = acc[3] / 255.0;
                if a_norm > 1e-4 {
                    out[dst] = (acc[0] / a_norm).round().clamp(0.0, 255.0) as u8;
                    out[dst + 1] = (acc[1] / a_norm).round().clamp(0.0, 255.0) as u8;
                    out[dst + 2] = (acc[2] / a_norm).round().clamp(0.0, 255.0) as u8;
                }
                out[dst + 3] = acc[3].round().clamp(0.0, 255.0) as u8;
            } else {
                out[dst] = acc[0].round().clamp(0.0, 255.0) as u8;
                out[dst + 1] = acc[1].round().clamp(0.0, 255.0) as u8;
                out[dst + 2] = acc[2].round().clamp(0.0, 255.0) as u8;
                out[dst + 3] = 255;
            }
        }
    }
    RgbaImage::from_raw(w, h, out).expect("rgba size matches")
}

/// Adjust brightness (matching PIL `ImageEnhance.Brightness`).
pub fn adjust_brightness(img: &RgbaImage, factor: f64) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for ch in &mut p.0[..3] {
            *ch = (f64::from(*ch) * factor).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Adjust contrast (matching PIL `ImageEnhance.Contrast`).
pub fn adjust_contrast(img: &RgbaImage, factor: f64) -> RgbaImage {
    let mut sum_luma = 0.0f64;
    let count = (img.width() * img.height()) as f64;
    if count <= 0.0 {
        return img.clone();
    }
    for p in img.pixels() {
        sum_luma +=
            0.299 * f64::from(p.0[0]) + 0.587 * f64::from(p.0[1]) + 0.114 * f64::from(p.0[2]);
    }
    let mean = sum_luma / count;
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for ch in &mut p.0[..3] {
            let v = mean + (f64::from(*ch) - mean) * factor;
            *ch = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Adjust color saturation (matching PIL `ImageEnhance.Color`).
pub fn adjust_saturation(img: &RgbaImage, factor: f64) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let r = f64::from(p.0[0]);
        let g = f64::from(p.0[1]);
        let b = f64::from(p.0[2]);
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        p.0[0] = (luma + (r - luma) * factor).round().clamp(0.0, 255.0) as u8;
        p.0[1] = (luma + (g - luma) * factor).round().clamp(0.0, 255.0) as u8;
        p.0[2] = (luma + (b - luma) * factor).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Convert RGBA image to grayscale `GrayImage` (BT.601 luma).
pub fn to_grayscale(img: &RgbaImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let raw: Vec<u8> = img
        .pixels()
        .map(|p| {
            (0.299 * f32::from(p.0[0]) + 0.587 * f32::from(p.0[1]) + 0.114 * f32::from(p.0[2]))
                .round()
                .clamp(0.0, 255.0) as u8
        })
        .collect();
    GrayImage::from_raw(w, h, raw).expect("grayscale size matches")
}

fn autocontrast_lut(hist: &[usize; 256], cut: usize) -> [u8; 256] {
    let mut lo = 0usize;
    let mut acc = 0usize;
    for (i, &c) in hist.iter().enumerate() {
        acc += c;
        if acc > cut {
            lo = i;
            break;
        }
    }
    let mut hi = 255usize;
    acc = 0;
    for (i, &c) in hist.iter().enumerate().rev() {
        acc += c;
        if acc > cut {
            hi = i;
            break;
        }
    }
    let mut lut = [0u8; 256];
    if hi <= lo {
        for (i, entry) in lut.iter_mut().enumerate() {
            *entry = i as u8;
        }
        return lut;
    }
    let scale = 255.0 / (hi - lo) as f64;
    for (i, entry) in lut.iter_mut().enumerate() {
        *entry = if i <= lo {
            0
        } else if i >= hi {
            255
        } else {
            ((i - lo) as f64 * scale).round().clamp(0.0, 255.0) as u8
        };
    }
    lut
}

/// Autocontrast on a grayscale image with `cutoff_pct` percent histogram clipping on each tail.
pub fn autocontrast_luma(img: &GrayImage, cutoff_pct: f64) -> GrayImage {
    let total = (img.width() * img.height()) as f64;
    if total <= 0.0 {
        return img.clone();
    }
    let mut hist = [0usize; 256];
    for p in img.pixels() {
        hist[usize::from(p.0[0])] += 1;
    }
    let lut = autocontrast_lut(&hist, (total * cutoff_pct / 100.0).floor() as usize);
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p.0[0] = lut[usize::from(p.0[0])];
    }
    out
}

/// Autocontrast per RGB channel (preserving alpha) with `cutoff_pct` tail clipping.
fn autocontrast_rgba(img: &RgbaImage, cutoff_pct: f64) -> RgbaImage {
    let total = (img.width() * img.height()) as f64;
    if total <= 0.0 {
        return img.clone();
    }
    let cut = (total * cutoff_pct / 100.0).floor() as usize;
    let mut luts = [[0u8; 256]; 3];
    for (ch, lut) in luts.iter_mut().enumerate() {
        let mut hist = [0usize; 256];
        for p in img.pixels() {
            hist[usize::from(p.0[ch])] += 1;
        }
        *lut = autocontrast_lut(&hist, cut);
    }
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p.0[0] = luts[0][usize::from(p.0[0])];
        p.0[1] = luts[1][usize::from(p.0[1])];
        p.0[2] = luts[2][usize::from(p.0[2])];
    }
    out
}

/// Lift luminance and contrast for images revealed through glyph masks (Style 3 `404`).
pub fn luminous(img: &RgbaImage, target: f64, floor: f64, saturation: f64) -> RgbaImage {
    let sat = adjust_saturation(img, saturation);
    let auto = autocontrast_rgba(&sat, 1.0);
    let mut sum = 0.0f64;
    let count = (auto.width() * auto.height() * 3) as f64;
    for p in auto.pixels() {
        sum += f64::from(p.0[0]) + f64::from(p.0[1]) + f64::from(p.0[2]);
    }
    let mean = (sum / count.max(1.0)) / 255.0;
    let gamma = if mean > 0.01 && mean < target / 255.0 {
        (target / 255.0).ln() / mean.ln()
    } else {
        1.0
    };
    let floor_norm = floor / 255.0;
    let mut lut = [0u8; 256];
    for (i, entry) in lut.iter_mut().enumerate() {
        let norm = (i as f64 / 255.0).powf(gamma);
        let lifted = floor_norm + norm * (1.0 - floor_norm);
        *entry = (lifted * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    let mut out = auto;
    for p in out.pixels_mut() {
        p.0[0] = lut[usize::from(p.0[0])];
        p.0[1] = lut[usize::from(p.0[1])];
        p.0[2] = lut[usize::from(p.0[2])];
    }
    out
}

/// Premultiplied-alpha directional motion streak blur.
pub fn streak(img: &RgbaImage, dx: f64, dy: f64, taps: usize) -> RgbaImage {
    if dx.hypot(dy) < 1.5 || taps <= 1 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let wi = w as isize;
    let hi = h as isize;
    let src = img.as_raw();
    let mut premul = vec![0.0f32; src.len()];
    for (dst, px) in premul
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0.iter())
    {
        let a = f32::from(px[3]) / 255.0;
        dst[0] = f32::from(px[0]) * a;
        dst[1] = f32::from(px[1]) * a;
        dst[2] = f32::from(px[2]) * a;
        dst[3] = f32::from(px[3]);
    }

    let mut total = vec![0.0f32; src.len()];
    for tap in 0..taps {
        let ratio = tap as f64 / (taps - 1) as f64 - 0.5;
        let sx_off = (dx * ratio).round() as isize;
        let sy_off = (dy * ratio).round() as isize;
        if sx_off.abs() >= wi || sy_off.abs() >= hi {
            continue;
        }
        let y_dst_start = sy_off.max(0);
        let y_dst_end = (hi + sy_off).min(hi);
        let x_dst_start = sx_off.max(0);
        let x_dst_end = (wi + sx_off).min(wi);

        for dy_i in y_dst_start..y_dst_end {
            let sy_i = (dy_i - sy_off) as usize;
            let dst_row = (dy_i as usize) * (w as usize) * 4;
            let src_row = sy_i * (w as usize) * 4;
            for dx_i in x_dst_start..x_dst_end {
                let sx_i = (dx_i - sx_off) as usize;
                let s_idx = src_row + sx_i * 4;
                let d_idx = dst_row + (dx_i as usize) * 4;
                total[d_idx] += premul[s_idx];
                total[d_idx + 1] += premul[s_idx + 1];
                total[d_idx + 2] += premul[s_idx + 2];
                total[d_idx + 3] += premul[s_idx + 3];
            }
        }
    }

    let inv_taps = 1.0 / taps as f32;
    let mut out = vec![0u8; src.len()];
    for (dst, acc) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(total.as_chunks::<4>().0.iter())
    {
        let a = acc[3] * inv_taps;
        let cover = a / 255.0;
        if cover > 1e-4 {
            dst[0] = ((acc[0] * inv_taps) / cover).round().clamp(0.0, 255.0) as u8;
            dst[1] = ((acc[1] * inv_taps) / cover).round().clamp(0.0, 255.0) as u8;
            dst[2] = ((acc[2] * inv_taps) / cover).round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = a.round().clamp(0.0, 255.0) as u8;
    }
    RgbaImage::from_raw(w, h, out).expect("streak output size matches")
}
