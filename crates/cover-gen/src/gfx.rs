//! Pure-Rust 2D pixel buffer primitives, masks, shadows, and compositing.

use image::GrayImage;
use image::Luma;
use image::Rgba;
use image::RgbaImage;

use crate::canvas::rounded_mask;
use crate::filter;

/// Create a transparent RGBA image buffer.
pub fn rgba_new(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width.max(1), height.max(1), Rgba([0, 0, 0, 0]))
}

/// Create an RGBA image buffer filled with a solid color.
pub fn rgba_filled(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(width.max(1), height.max(1), Rgba(color))
}

/// Create a solid-color RGBA image whose alpha channel comes from a `[0, 1]` float array.
pub fn rgba_from_alpha(color: [u8; 3], alpha: &[f32], width: u32, height: u32) -> RgbaImage {
    let mut img = rgba_new(width, height);
    for (p, &a) in img.pixels_mut().zip(alpha.iter()) {
        p.0 = [
            color[0],
            color[1],
            color[2],
            (a.clamp(0.0, 1.0) * 255.0) as u8,
        ];
    }
    img
}

/// Extract the alpha channel as a `GrayImage`.
pub fn get_alpha(img: &RgbaImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let raw: Vec<u8> = img.pixels().map(|p| p.0[3]).collect();
    GrayImage::from_raw(w, h, raw).expect("alpha buffer size matches dimensions")
}

/// Replace the alpha channel of an `RgbaImage` from a `GrayImage`.
pub fn put_alpha(img: &mut RgbaImage, alpha: &GrayImage) {
    for (p, a) in img.pixels_mut().zip(alpha.pixels()) {
        p.0[3] = a.0[0];
    }
}

/// Return a copy of `img` with alpha scaled by `amount` (`0.0..=1.0`).
pub fn with_alpha(img: &RgbaImage, amount: f64) -> RgbaImage {
    if amount >= 1.0 {
        return img.clone();
    }
    let scale = amount.max(0.0);
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p.0[3] = (f64::from(p.0[3]) * scale).clamp(0.0, 255.0) as u8;
    }
    out
}

/// Scale a `GrayImage` by a constant factor and clamp to `0..=255`.
pub fn scale_luma(img: &GrayImage, factor: f64) -> GrayImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p.0[0] = (f64::from(p.0[0]) * factor).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Multiply two `GrayImage` masks pixel-wise (`a * b / 255`).
pub fn multiply_luma(a: &GrayImage, b: &GrayImage) -> GrayImage {
    let (w, h) = a.dimensions();
    let mut out = GrayImage::new(w, h);
    for ((dst, pa), pb) in out.pixels_mut().zip(a.pixels()).zip(b.pixels()) {
        dst.0[0] = ((u16::from(pa.0[0]) * u16::from(pb.0[0]) + 127) / 255) as u8;
    }
    out
}

/// Multiply the alpha channel of `img` by a `GrayImage` mask (must share dimensions).
pub fn multiply_alpha(img: &mut RgbaImage, mask: &GrayImage) {
    for (p, m) in img.pixels_mut().zip(mask.pixels()) {
        p.0[3] = ((u16::from(p.0[3]) * u16::from(m.0[0]) + 127) / 255) as u8;
    }
}

/// Subtract `b` from `a` clamped at 0 (`max(0, a - b)`).
pub fn subtract_luma(a: &GrayImage, b: &GrayImage) -> GrayImage {
    let (w, h) = a.dimensions();
    let mut out = GrayImage::new(w, h);
    for ((dst, pa), pb) in out.pixels_mut().zip(a.pixels()).zip(b.pixels()) {
        dst.0[0] = pa.0[0].saturating_sub(pb.0[0]);
    }
    out
}

/// Linear blend of two identically sized RGBA images: `a * (1 - t) + b * t`.
pub fn blend_rgba(a: &RgbaImage, b: &RgbaImage, t: f64) -> RgbaImage {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    let mut out = rgba_new(a.width(), a.height());
    let inv = 1.0 - t;
    for ((dst, pa), pb) in out.pixels_mut().zip(a.pixels()).zip(b.pixels()) {
        for c in 0..4 {
            dst.0[c] = (f64::from(pa.0[c]) * inv + f64::from(pb.0[c]) * t)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Porter-Duff SourceOver composite of `src` onto `dst` at signed `(x, y)` with clipping.
pub fn composite_at(dst: &mut RgbaImage, src: &RgbaImage, x: f64, y: f64) {
    let ox = x.round() as i64;
    let oy = y.round() as i64;
    let dw = i64::from(dst.width());
    let dh = i64::from(dst.height());
    let sw = i64::from(src.width());
    let sh = i64::from(src.height());

    let x_start = ox.max(0);
    let y_start = oy.max(0);
    let x_end = (ox + sw).min(dw);
    let y_end = (oy + sh).min(dh);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    let dst_buf = dst.as_mut();
    let src_buf = src.as_raw();
    let dw_usize = dw as usize;
    let sw_usize = sw as usize;

    for dy in y_start..y_end {
        let sy = (dy - oy) as usize;
        let dst_row = (dy as usize) * dw_usize * 4;
        let src_row = sy * sw_usize * 4;
        for dx in x_start..x_end {
            let sx = (dx - ox) as usize;
            let s_idx = src_row + sx * 4;
            let sa = src_buf[s_idx + 3];
            if sa == 0 {
                continue;
            }
            let d_idx = dst_row + (dx as usize) * 4;
            if sa == 255 {
                dst_buf[d_idx..d_idx + 4].copy_from_slice(&src_buf[s_idx..s_idx + 4]);
                continue;
            }
            let da = dst_buf[d_idx + 3];
            if da == 0 {
                dst_buf[d_idx..d_idx + 4].copy_from_slice(&src_buf[s_idx..s_idx + 4]);
                continue;
            }
            let sa_f = f32::from(sa) / 255.0;
            let da_f = f32::from(da) / 255.0;
            let out_a = sa_f + da_f * (1.0 - sa_f);
            if out_a <= 1e-6 {
                dst_buf[d_idx..d_idx + 4].fill(0);
                continue;
            }
            let inv_out_a = 1.0 / out_a;
            let da_term = da_f * (1.0 - sa_f);
            for c in 0..3 {
                let sc = f32::from(src_buf[s_idx + c]);
                let dc = f32::from(dst_buf[d_idx + c]);
                let out_c = (sc * sa_f + dc * da_term) * inv_out_a;
                dst_buf[d_idx + c] = out_c.round().clamp(0.0, 255.0) as u8;
            }
            dst_buf[d_idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Composite `src` over `dst` at `(0, 0)`.
pub fn alpha_composite(dst: &mut RgbaImage, src: &RgbaImage) {
    composite_at(dst, src, 0.0, 0.0);
}

/// Paste `src` onto `dst` at `(x, y)` using `mask` (`Luma`) as coverage, mirroring PIL `paste(...,
/// mask)`.
pub fn paste_masked(dst: &mut RgbaImage, src: &RgbaImage, mask: &GrayImage, x: i64, y: i64) {
    let dw = i64::from(dst.width());
    let dh = i64::from(dst.height());
    let sw = i64::from(src.width().min(mask.width()));
    let sh = i64::from(src.height().min(mask.height()));

    let x_start = x.max(0);
    let y_start = y.max(0);
    let x_end = (x + sw).min(dw);
    let y_end = (y + sh).min(dh);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    for dy in y_start..y_end {
        let sy = (dy - y) as u32;
        for dx in x_start..x_end {
            let sx = (dx - x) as u32;
            let m = mask.get_pixel(sx, sy).0[0];
            if m == 0 {
                continue;
            }
            let sp = src.get_pixel(sx, sy).0;
            if m == 255 {
                dst.put_pixel(dx as u32, dy as u32, Rgba(sp));
            } else {
                let dp = dst.get_pixel_mut(dx as u32, dy as u32);
                let mf = u16::from(m);
                let inv = 255 - mf;
                for c in 0..4 {
                    dp.0[c] =
                        ((u16::from(sp[c]) * mf + u16::from(dp.0[c]) * inv + 127) / 255) as u8;
                }
            }
        }
    }
}

/// Paste a `GrayImage` onto another `GrayImage` at `(x, y)` with clipping.
pub fn paste_luma(dst: &mut GrayImage, src: &GrayImage, x: i64, y: i64) {
    let dw = i64::from(dst.width());
    let dh = i64::from(dst.height());
    let sw = i64::from(src.width());
    let sh = i64::from(src.height());

    let x_start = x.max(0);
    let y_start = y.max(0);
    let x_end = (x + sw).min(dw);
    let y_end = (y + sh).min(dh);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    for dy in y_start..y_end {
        let sy = (dy - y) as u32;
        for dx in x_start..x_end {
            let sx = (dx - x) as u32;
            dst.put_pixel(dx as u32, dy as u32, Luma([src.get_pixel(sx, sy).0[0]]));
        }
    }
}

/// Paint solid `color` onto `dst` clipped by `mask` at `(x, y)`.
pub fn paste_solid_masked(dst: &mut RgbaImage, color: [u8; 4], mask: &GrayImage, x: i64, y: i64) {
    let src = rgba_filled(mask.width(), mask.height(), color);
    paste_masked(dst, &src, mask, x, y);
}

/// Crop a sub-rectangle from an `RgbaImage`, clamped to bounds.
pub fn crop_rgba(img: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> RgbaImage {
    let x0 = x0.min(img.width());
    let y0 = y0.min(img.height());
    let x1 = x1.min(img.width()).max(x0);
    let y1 = y1.min(img.height()).max(y0);
    let w = (x1 - x0).max(1);
    let h = (y1 - y0).max(1);
    if x1 == x0 || y1 == y0 {
        return rgba_new(1, 1);
    }
    image::imageops::crop_imm(img, x0, y0, w, h).to_image()
}

/// Find the tight bounding box `(x0, y0, x1, y1)` of non-zero alpha pixels.
pub fn alpha_bbox(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] > 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    found.then_some((min_x, min_y, max_x, max_y))
}

/// Rounded card drop shadow layer on a full canvas of `size`.
pub fn shadow_layer(
    size: (u32, u32),
    box_rect: (i32, i32, i32, i32),
    radius: f32,
    blur: f32,
    alpha: f64,
    offset_y: i32,
) -> RgbaImage {
    let (x0, y0, x1, y1) = box_rect;
    let bw = (x1 - x0).max(1) as u32;
    let bh = (y1 - y0).max(1) as u32;
    let mut mask = GrayImage::new(size.0, size.1);
    let card_mask = rounded_mask(bw, bh, radius);
    paste_luma(
        &mut mask,
        &card_mask,
        i64::from(x0),
        i64::from(y0 + offset_y),
    );
    let blurred = filter::gaussian_blur_luma(&mask, blur.max(0.6));
    let scaled = scale_luma(&blurred, alpha);
    let mut out = rgba_new(size.0, size.1);
    put_alpha(&mut out, &scaled);
    out
}

/// Localized drop shadow around an RGBA layer's alpha channel, composited onto `canvas`.
pub fn drop_shadow(
    canvas: &mut RgbaImage,
    layer: &RgbaImage,
    x_pos: f64,
    y_pos: f64,
    blur: f32,
    alpha: f64,
    dx: f64,
    dy: f64,
) {
    if alpha <= 0.0 {
        return;
    }
    let pad = (blur * 2.5).ceil() as u32 + 1;
    let mw = layer.width() + 2 * pad;
    let mh = layer.height() + 2 * pad;
    let mut mask = GrayImage::new(mw, mh);
    let layer_alpha = get_alpha(layer);
    paste_luma(&mut mask, &layer_alpha, i64::from(pad), i64::from(pad));
    let blurred = if blur > 0.3 {
        filter::gaussian_blur_luma(&mask, blur)
    } else {
        mask
    };
    let scaled = scale_luma(&blurred, alpha);
    let mut shadow = rgba_new(mw, mh);
    put_alpha(&mut shadow, &scaled);
    composite_at(
        canvas,
        &shadow,
        x_pos - f64::from(pad) + dx,
        y_pos - f64::from(pad) + dy,
    );
}
