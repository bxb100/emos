//! SIMD-accelerated image resizing, cropping, rotation, and perspective/bilinear warps.

use fast_image_resize::FilterType;
use fast_image_resize::ResizeAlg;
use fast_image_resize::ResizeOptions;
use fast_image_resize::Resizer;
use image::GrayImage;
use image::RgbaImage;

use crate::gfx::composite_at;

/// Resampling filter matching PIL equivalents.
#[derive(Debug, Clone, Copy)]
pub enum Resample {
    Nearest,
    Bilinear,
    Bicubic,
    Lanczos,
    Box,
}

impl Resample {
    fn to_alg(self) -> ResizeAlg {
        match self {
            Self::Nearest => ResizeAlg::Nearest,
            Self::Bilinear => ResizeAlg::Convolution(FilterType::Bilinear),
            Self::Bicubic => ResizeAlg::Convolution(FilterType::CatmullRom),
            Self::Lanczos => ResizeAlg::Convolution(FilterType::Lanczos3),
            Self::Box => ResizeAlg::Convolution(FilterType::Box),
        }
    }
}

/// Resize an `RgbaImage` using `fast_image_resize` SIMD paths.
pub fn resize_rgba(src: &RgbaImage, dst_w: u32, dst_h: u32, resample: Resample) -> RgbaImage {
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    if src.width() == dw && src.height() == dh {
        return src.clone();
    }
    let mut dst = RgbaImage::new(dw, dh);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(resample.to_alg());
    resizer
        .resize(src, &mut dst, &opts)
        .expect("rgba resize dimensions match");
    dst
}

/// Resize a `GrayImage` using `fast_image_resize`.
pub fn resize_luma(src: &GrayImage, dst_w: u32, dst_h: u32, resample: Resample) -> GrayImage {
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    if src.width() == dw && src.height() == dh {
        return src.clone();
    }
    let mut dst = GrayImage::new(dw, dh);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(resample.to_alg());
    resizer
        .resize(src, &mut dst, &opts)
        .expect("luma resize dimensions match");
    dst
}

/// Crop sub-rectangle `(left, top, right, bottom)` (in source pixel units) and resize to `(dst_w,
/// dst_h)`.
pub fn crop_resize_rgba(
    src: &RgbaImage,
    box_rect: (f64, f64, f64, f64),
    dst_w: u32,
    dst_h: u32,
    resample: Resample,
) -> RgbaImage {
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    let (l, t, r, b) = box_rect;
    let sw = f64::from(src.width());
    let sh = f64::from(src.height());
    let left = l.clamp(0.0, sw - 1.0);
    let top = t.clamp(0.0, sh - 1.0);
    let width = (r - left).clamp(1.0, sw - left);
    let height = (b - top).clamp(1.0, sh - top);

    let mut dst = RgbaImage::new(dw, dh);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new()
        .resize_alg(resample.to_alg())
        .crop(left, top, width, height);
    resizer
        .resize(src, &mut dst, &opts)
        .expect("crop resize dimensions match");
    dst
}

/// Center-fit (cover) `src` into `(dst_w, dst_h)` without distortion, matching `ImageOps.fit`.
pub fn fit_rgba(src: &RgbaImage, dst_w: u32, dst_h: u32, resample: Resample) -> RgbaImage {
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    let src_aspect = f64::from(src.width()) / f64::from(src.height()).max(1.0);
    let dst_aspect = f64::from(dw) / f64::from(dh);
    let (crop_w, crop_h) = if src_aspect > dst_aspect {
        (
            f64::from(src.height()) * dst_aspect,
            f64::from(src.height()),
        )
    } else {
        (f64::from(src.width()), f64::from(src.width()) / dst_aspect)
    };
    let left = (f64::from(src.width()) - crop_w) * 0.5;
    let top = (f64::from(src.height()) - crop_h) * 0.5;
    crop_resize_rgba(
        src,
        (left, top, left + crop_w, top + crop_h),
        dw,
        dh,
        resample,
    )
}

/// Pan and zoom `img` inside its existing dimensions, cropping overflow.
pub fn slid(img: &RgbaImage, zoom: f64, pan_x: f64, pan_y: f64) -> RgbaImage {
    let zoom = zoom.max(1.0);
    if (zoom - 1.0).abs() < 1e-9 && pan_x == 0.0 && pan_y == 0.0 {
        return img.clone();
    }
    let w = f64::from(img.width());
    let h = f64::from(img.height());
    let crop_w = w / zoom;
    let crop_h = h / zoom;
    let left = ((w - crop_w) * 0.5 + pan_x * crop_w).clamp(0.0, w - crop_w);
    let top = ((h - crop_h) * 0.5 + pan_y * crop_h).clamp(0.0, h - crop_h);
    crop_resize_rgba(
        img,
        (left, top, left + crop_w, top + crop_h),
        img.width(),
        img.height(),
        Resample::Bilinear,
    )
}

/// Solve 8x8 linear system for homography mapping output `(x, y)` to source `(u, v)`.
fn perspective_coefficients(target: [(f64, f64); 4], width: f64, height: f64) -> [f64; 8] {
    let source = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
    let mut a = [[0.0f64; 9]; 8];
    for (idx, (&(xp, yp), &(up, vp))) in target.iter().zip(source.iter()).enumerate() {
        let r0 = idx * 2;
        a[r0] = [xp, yp, 1.0, 0.0, 0.0, 0.0, -up * xp, -up * yp, up];
        a[r0 + 1] = [0.0, 0.0, 0.0, xp, yp, 1.0, -vp * xp, -vp * yp, vp];
    }
    // Gaussian elimination with partial pivoting.
    for col in 0..8 {
        let mut pivot = col;
        for row in (col + 1)..8 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        a.swap(col, pivot);
        let div = a[col][col];
        if div.abs() < 1e-12 {
            continue;
        }
        for item in a[col].iter_mut().skip(col) {
            *item /= div;
        }
        for row in 0..8 {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor != 0.0 {
                for c in col..9 {
                    a[row][c] -= factor * a[col][c];
                }
            }
        }
    }
    [
        a[0][8], a[1][8], a[2][8], a[3][8], a[4][8], a[5][8], a[6][8], a[7][8],
    ]
}

#[inline]
fn sample_bilinear_rgba(src: &[u8], sw: i32, sh: i32, u: f64, v: f64) -> [u8; 4] {
    if u < -0.5 || v < -0.5 || u > f64::from(sw) - 0.5 || v > f64::from(sh) - 0.5 {
        return [0, 0, 0, 0];
    }
    let ux = u.clamp(0.0, f64::from(sw - 1));
    let vy = v.clamp(0.0, f64::from(sh - 1));
    let x0 = ux.floor() as i32;
    let y0 = vy.floor() as i32;
    let x1 = (x0 + 1).min(sw - 1);
    let y1 = (y0 + 1).min(sh - 1);
    let fx = (ux - f64::from(x0)) as f32;
    let fy = (vy - f64::from(y0)) as f32;
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    let sw_u = sw as usize;
    let i00 = ((y0 as usize) * sw_u + (x0 as usize)) * 4;
    let i10 = ((y0 as usize) * sw_u + (x1 as usize)) * 4;
    let i01 = ((y1 as usize) * sw_u + (x0 as usize)) * 4;
    let i11 = ((y1 as usize) * sw_u + (x1 as usize)) * 4;

    let mut out = [0u8; 4];
    for c in 0..4 {
        let val = f32::from(src[i00 + c]) * w00
            + f32::from(src[i10 + c]) * w10
            + f32::from(src[i01 + c]) * w01
            + f32::from(src[i11 + c]) * w11;
        out[c] = val.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Warp an RGBA card onto `canvas` at 4 destination corners `(tl, tr, br, bl)` with 2x
/// supersampling.
pub fn warp_onto(
    canvas: &mut RgbaImage,
    card: &RgbaImage,
    quad: [(f64, f64); 4],
    supersample: u32,
) {
    let x0 = quad
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as u32;
    let y0 = quad
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as u32;
    let x1 = quad
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(f64::from(canvas.width())) as u32;
    let y1 = quad
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(f64::from(canvas.height())) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let ss = supersample.max(1);
    let local_w = (x1 - x0) * ss;
    let local_h = (y1 - y0) * ss;
    let mut local_quad = [(0.0, 0.0); 4];
    for (i, &(qx, qy)) in quad.iter().enumerate() {
        local_quad[i] = (
            (qx - f64::from(x0)) * f64::from(ss),
            (qy - f64::from(y0)) * f64::from(ss),
        );
    }
    let c = perspective_coefficients(
        local_quad,
        f64::from(card.width()),
        f64::from(card.height()),
    );

    let sw = card.width() as i32;
    let sh = card.height() as i32;
    let card_raw = card.as_raw();
    let mut warped = RgbaImage::new(local_w, local_h);
    let dst_raw = warped.as_mut();
    for py in 0..local_h {
        let fy = f64::from(py) + 0.5;
        let row = (py as usize) * (local_w as usize) * 4;
        for px in 0..local_w {
            let fx = f64::from(px) + 0.5;
            let denom = c[6] * fx + c[7] * fy + 1.0;
            if denom.abs() < 1e-9 {
                continue;
            }
            let u = (c[0] * fx + c[1] * fy + c[2]) / denom;
            let v = (c[3] * fx + c[4] * fy + c[5]) / denom;
            let rgba = sample_bilinear_rgba(card_raw, sw, sh, u - 0.5, v - 0.5);
            let idx = row + (px as usize) * 4;
            dst_raw[idx..idx + 4].copy_from_slice(&rgba);
        }
    }

    let down = if ss > 1 {
        resize_rgba(&warped, x1 - x0, y1 - y0, Resample::Box)
    } else {
        warped
    };
    composite_at(canvas, &down, f64::from(x0), f64::from(y0));
}

/// Rotate an RGBA image counter-clockwise by `angle_deg` (`expand=True`, bilinear).
/// Note: matches PIL `image.rotate(angle_deg, resample=BILINEAR, expand=True)`.
pub fn rotate_ccw_expand(src: &RgbaImage, angle_deg: f64) -> RgbaImage {
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let sw = f64::from(src.width());
    let sh = f64::from(src.height());
    let dw = (sw * cos_a.abs() + sh * sin_a.abs()).ceil().max(1.0) as u32;
    let dh = (sw * sin_a.abs() + sh * cos_a.abs()).ceil().max(1.0) as u32;

    let scx = sw * 0.5;
    let scy = sh * 0.5;
    let dcx = f64::from(dw) * 0.5;
    let dcy = f64::from(dh) * 0.5;
    let src_raw = src.as_raw();
    let sw_i = src.width() as i32;
    let sh_i = src.height() as i32;

    let mut out = RgbaImage::new(dw, dh);
    let dst_raw = out.as_mut();
    // In screen coordinates (y downward), CCW visual rotation by `rad` maps output
    // offset (dx, dy) back to source offset (cos*dx - sin*dy, sin*dx + cos*dy).
    for y in 0..dh {
        let dy = f64::from(y) + 0.5 - dcy;
        let row = (y as usize) * (dw as usize) * 4;
        for x in 0..dw {
            let dx = f64::from(x) + 0.5 - dcx;
            let u = scx + cos_a * dx - sin_a * dy - 0.5;
            let v = scy + sin_a * dx + cos_a * dy - 0.5;
            let rgba = sample_bilinear_rgba(src_raw, sw_i, sh_i, u, v);
            let idx = row + (x as usize) * 4;
            dst_raw[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
    out
}

/// Rotate an RGBA image by exact 90 degrees counter-clockwise (`ROTATE_90` in PIL).
pub fn rotate_90_ccw(src: &RgbaImage) -> RgbaImage {
    image::imageops::rotate270(src)
}

/// Bilinear warp using dense per-pixel source `(sx, sy)` arrays (matching Style 16
/// `_warp_bilinear`).
pub fn bilinear_warp(src: &RgbaImage, src_x: &[f32], src_y: &[f32]) -> RgbaImage {
    let (w, h) = src.dimensions();
    let sw_i = w as i32;
    let sh_i = h as i32;
    let src_raw = src.as_raw();
    let mut out = RgbaImage::new(w, h);
    let dst_raw = out.as_mut();
    for (idx, (&u, &v)) in src_x.iter().zip(src_y.iter()).enumerate() {
        let rgba = sample_bilinear_rgba(src_raw, sw_i, sh_i, f64::from(u), f64::from(v));
        let d = idx * 4;
        dst_raw[d..d + 4].copy_from_slice(&rgba);
    }
    out
}
