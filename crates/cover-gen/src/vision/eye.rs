//! Almond-eye framing search (`EYE_BOX_FRAC` + `find_best_eye_window`) for Style 16 (`窥视`).

use std::path::Path;
use std::sync::OnceLock;

use image::RgbaImage;

use super::faces::FaceBox;
use super::faces::detect_faces;
use crate::color::rgb_to_hsv;
use crate::warp::Resample;
use crate::warp::crop_resize_rgba;
use crate::warp::resize_rgba;

pub const EYE_CX: f64 = 0.50;
pub const EYE_CY: f64 = 0.385;
pub const EYE_RX: f64 = 0.415;
pub const EYE_RY: f64 = 0.290;
pub const EYE_POW: f64 = 1.18;

pub const EYE_BOX_FRAC: (f64, f64, f64, f64) = (0.070, 0.080, 0.930, 0.690);

const EYE_FACE_WIDTH: u32 = 384;
const GRID_W: usize = 64;
const GRID_H: usize = 36;

struct EyeGrids {
    raw_m: Vec<f32>,
    rim_m: Vec<f32>,
    sweet_m: Vec<f32>,
    raw_ig: Vec<f64>,
    safe_ig: Vec<f64>,
    sweet_total: f64,
}

static EYE_GRIDS: OnceLock<EyeGrids> = OnceLock::new();

fn build_integral_f32(vals: &[f32], w: usize, h: usize) -> Vec<f64> {
    let stride = w + 1;
    let mut ig = vec![0.0f64; (h + 1) * stride];
    for y in 0..h {
        let mut row_sum = 0.0f64;
        for x in 0..w {
            row_sum += f64::from(vals[y * w + x]);
            ig[(y + 1) * stride + x + 1] = ig[y * stride + x + 1] + row_sum;
        }
    }
    ig
}

fn eye_grids() -> &'static EyeGrids {
    EYE_GRIDS.get_or_init(|| {
        let n = GRID_W * GRID_H;
        let mut raw_m = vec![0.0f32; n];
        let mut safe_m = vec![0.0f32; n];
        let mut rim_m = vec![0.0f32; n];
        let mut sweet_m = vec![0.0f32; n];
        let mut sweet_total = 0.0f64;

        for row in 0..GRID_H {
            let v = (row as f64 + 0.5) / GRID_H as f64;
            let y = EYE_BOX_FRAC.1 + v * (EYE_BOX_FRAC.3 - EYE_BOX_FRAC.1);
            for col in 0..GRID_W {
                let u = (col as f64 + 0.5) / GRID_W as f64;
                let x = EYE_BOX_FRAC.0 + u * (EYE_BOX_FRAC.2 - EYE_BOX_FRAC.0);
                let nx = (x - EYE_CX) / EYE_RX;
                let bound = EYE_RY * (1.0 - nx * nx).max(0.0).powf(EYE_POW);
                let inward = bound - (y - EYE_CY).abs();

                let raw = if inward > 0.0 { 1.0f32 } else { 0.0 };
                let safe = if inward >= 0.032 && nx.abs() <= 0.88 {
                    1.0f32
                } else {
                    0.0
                };
                let rim = (raw - safe).clamp(0.0, 1.0);
                let g = (-(((u - 0.50) / 0.28).powi(2) + ((v - 0.50) / 0.32).powi(2))).exp() as f32;
                let sweet = safe * g;

                let idx = row * GRID_W + col;
                raw_m[idx] = raw;
                safe_m[idx] = safe;
                rim_m[idx] = rim;
                sweet_m[idx] = sweet;
                sweet_total += f64::from(sweet);
            }
        }

        let raw_ig = build_integral_f32(&raw_m, GRID_W, GRID_H);
        let safe_ig = build_integral_f32(&safe_m, GRID_W, GRID_H);
        EyeGrids {
            raw_m,
            rim_m,
            sweet_m,
            raw_ig,
            safe_ig,
            sweet_total: sweet_total.max(1e-6),
        }
    })
}

#[inline]
fn box_mean(ig: &[f64], x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let cx0 = x0.clamp(0.0, 1.0);
    let cy0 = y0.clamp(0.0, 1.0);
    let cx1 = x1.clamp(0.0, 1.0);
    let cy1 = y1.clamp(0.0, 1.0);
    if cx1 <= cx0 || cy1 <= cy0 {
        return 0.0;
    }
    let full_area = ((x1 - x0) * (y1 - y0)).max(1e-9);
    let in_frac = ((cx1 - cx0) * (cy1 - cy0)) / full_area;

    let c0 = ((cx0 * GRID_W as f64).floor() as usize).clamp(0, GRID_W - 1);
    let c1 = ((cx1 * GRID_W as f64).ceil() as usize).clamp(c0 + 1, GRID_W);
    let r0 = ((cy0 * GRID_H as f64).floor() as usize).clamp(0, GRID_H - 1);
    let r1 = ((cy1 * GRID_H as f64).ceil() as usize).clamp(r0 + 1, GRID_H);
    let stride = GRID_W + 1;
    let sum =
        ig[r1 * stride + c1] - ig[r0 * stride + c1] - ig[r1 * stride + c0] + ig[r0 * stride + c0];
    let cells = ((r1 - r0) * (c1 - c0)).max(1) as f64;
    (sum / cells) * in_frac
}

#[inline]
fn box_in_win(
    bx: (f64, f64, f64, f64),
    sx: f64,
    sy: f64,
    win_w: f64,
    win_h: f64,
) -> (f64, f64, f64, f64) {
    (
        (bx.0 - sx) / win_w,
        (bx.1 - sy) / win_h,
        (bx.2 - sx) / win_w,
        (bx.3 - sy) / win_h,
    )
}

/// Optimal eye-window placement and visibility diagnostics.
#[derive(Debug, Clone, Copy)]
pub struct EyePlacement {
    pub crop_box: (f64, f64, f64, f64),
    pub has_face: bool,
    pub head_vis: f64,
    pub head_clipped: bool,
}

fn linspace(start: f64, end: f64, count: usize) -> Vec<f64> {
    if count <= 1 {
        return vec![start];
    }
    (0..count)
        .map(|i| start + (end - start) * (i as f64) / ((count - 1) as f64))
        .collect()
}

/// Find the best crop window inside `image` to sit within Style 16's almond eye aperture.
pub fn find_best_eye_window(
    assets_dir: &Path,
    image: &RgbaImage,
    cache_key: Option<&str>,
    eye_aspect: f64,
    faces_opt: Option<&[FaceBox]>,
) -> EyePlacement {
    let grids = eye_grids();
    let (w, h) = image.dimensions();
    let src_aspect = f64::from(w) / f64::from(h).max(1.0);
    let is_poster = src_aspect < 0.9;

    let base_w = (eye_aspect / src_aspect).min(1.0);
    let base_h = (src_aspect / eye_aspect).min(1.0);

    let detected_owned: Vec<FaceBox>;
    let faces: &[FaceBox] = match faces_opt {
        Some(f) => f,
        None => {
            let det_w = w.min(EYE_FACE_WIDTH);
            let det_h =
                ((f64::from(h) * f64::from(det_w) / f64::from(w).max(1.0)).round() as u32).max(1);
            let thumb = if det_w < w {
                resize_rgba(image, det_w, det_h, Resample::Bilinear)
            } else {
                image.clone()
            };
            let eye_key = cache_key.map(|k| format!("{k}#eye{EYE_FACE_WIDTH}"));
            detected_owned = detect_faces(assets_dir, &thumb, eye_key.as_deref(), false);
            &detected_owned
        }
    };

    #[derive(Clone, Copy)]
    struct HeadInfo {
        head: (f64, f64, f64, f64),
        eyes: (f64, f64, f64, f64),
        weight: f64,
    }

    let mut heads: Vec<HeadInfo> = Vec::new();
    if !faces.is_empty() {
        let max_area = faces
            .iter()
            .map(|f| (f.x1 - f.x0) * (f.y1 - f.y0))
            .fold(1e-6f64, f64::max);
        for f in faces {
            let fw = f.x1 - f.x0;
            let fh = f.y1 - f.y0;
            let weight = ((fw * fh) / max_area).powf(0.75);
            if weight < 0.25 && fh < 0.09 {
                continue;
            }
            let head = (
                (f.x0 - fw * 0.28).max(0.0),
                (f.y0 - fh * 0.50).max(0.0),
                (f.x1 + fw * 0.28).min(1.0),
                (f.y1 + fh * 0.22).min(1.0),
            );
            let eyes = (
                f.x0 + fw * 0.12,
                f.y0 + fh * 0.22,
                f.x0 + fw * 0.88,
                f.y0 + fh * 0.52,
            );
            heads.push(HeadInfo { head, eyes, weight });
        }
        heads.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        heads.truncate(4);
    }

    let has_face = !heads.is_empty();
    let mut best_box = (
        (1.0 - base_w) * 0.5,
        (1.0 - base_h) * (if is_poster { 0.25 } else { 0.45 }),
        (1.0 + base_w) * 0.5,
        (1.0 + base_h) * 0.5,
    );
    let mut head_vis = 0.0f64;
    let mut head_clipped = false;

    if has_face {
        let main = heads[0];
        let zooms: &[f64] = if is_poster {
            &[1.0, 1.12, 1.24]
        } else {
            &[1.0, 1.08, 1.18, 1.30, 1.44]
        };
        let mut best_score = -1e9f64;
        let mut best_meta = (1.0f64, false);

        for &zoom in zooms {
            let win_w = base_w / zoom;
            let win_h = base_h / zoom;
            let max_sy = if is_poster {
                (0.78 - win_h).max(0.0)
            } else {
                (1.0 - win_h).max(0.0)
            };
            for sx in linspace(0.0, (1.0 - win_w).max(0.0), 13) {
                for sy in linspace(0.0, max_sy, 13) {
                    let hbox = box_in_win(main.head, sx, sy, win_w, win_h);
                    let ebox = box_in_win(main.eyes, sx, sy, win_w, win_h);
                    let safe_cov = box_mean(&grids.safe_ig, hbox.0, hbox.1, hbox.2, hbox.3);
                    let raw_cov = box_mean(&grids.raw_ig, hbox.0, hbox.1, hbox.2, hbox.3);
                    let eyes_cov = box_mean(&grids.safe_ig, ebox.0, ebox.1, ebox.2, ebox.3);

                    let mut score = 2.6 * safe_cov + 1.4 * eyes_cov + 0.6 * raw_cov;
                    if safe_cov < 0.88 {
                        score -= 3.2 * (0.88 - safe_cov);
                    }
                    if raw_cov < 0.94 {
                        score -= 4.0 * (0.94 - raw_cov);
                    }

                    let head_h = hbox.3 - hbox.1;
                    if head_h > 0.72 {
                        score -= 2.4 * (head_h - 0.72);
                    } else if head_h < 0.24 {
                        score -= 1.2 * (0.24 - head_h);
                    } else {
                        score -= 0.35 * (head_h - 0.48).abs();
                    }

                    let cx = (hbox.0 + hbox.2) * 0.5;
                    let cy = (hbox.1 + hbox.3) * 0.5;
                    score -= 0.72 * (cx - 0.50).abs() + 0.55 * (cy - 0.48).abs();
                    score -= 0.22 * (zoom - 1.0);

                    let mut any_clipped = safe_cov < 0.82 || raw_cov < 0.90 || eyes_cov < 0.88;
                    for other in &heads[1..] {
                        let obox = box_in_win(other.head, sx, sy, win_w, win_h);
                        let o_safe = box_mean(&grids.safe_ig, obox.0, obox.1, obox.2, obox.3);
                        let o_raw = box_mean(&grids.raw_ig, obox.0, obox.1, obox.2, obox.3);
                        if o_safe >= 0.84 {
                            score += 0.65 * other.weight;
                        } else if o_raw > 0.08 {
                            score -= 1.65 * other.weight * (0.90 - o_safe);
                            if other.weight >= 0.45 {
                                any_clipped = true;
                            }
                        }
                    }

                    if score > best_score {
                        best_score = score;
                        best_box = (sx, sy, sx + win_w, sy + win_h);
                        best_meta = (safe_cov, any_clipped);
                    }
                }
            }
        }
        head_vis = best_meta.0;
        head_clipped = best_meta.1;
    } else {
        let sw = 96u32;
        let sh = 54u32;
        let small = resize_rgba(image, sw, sh, Resample::Bilinear);
        let mut vals = vec![0.0f32; (sw * sh) as usize];
        let mut sats = vec![0.0f32; (sw * sh) as usize];
        for (i, p) in small.pixels().enumerate() {
            let (_h, s, v) = rgb_to_hsv([p.0[0], p.0[1], p.0[2]]);
            vals[i] = (v * 255.0) as f32;
            sats[i] = (s * 255.0) as f32;
        }
        let mut sal = vec![0.0f32; (sw * sh) as usize];
        let sw_u = sw as usize;
        let sh_u = sh as usize;
        for y in 0..sh_u {
            let y_bias = 1.22 - 0.50 * (y as f32 / (sh_u - 1) as f32);
            let poster_atten = if is_poster && y >= ((sh_u as f32 * 0.72) as usize) {
                0.25f32
            } else {
                1.0f32
            };
            for x in 0..sw_u {
                let idx = y * sw_u + x;
                let gx = if x == 0 {
                    0.0
                } else {
                    (vals[idx] - vals[idx - 1]).abs()
                };
                let gy = if y == 0 {
                    0.0
                } else {
                    (vals[idx] - vals[idx - sw_u]).abs()
                };
                sal[idx] = (gx + gy + 0.20 * sats[idx]) * y_bias * poster_atten;
            }
        }

        let mut best_score = -1e9f64;
        for zoom in [1.0, 1.12, 1.24] {
            let win_w = base_w / zoom;
            let win_h = base_h / zoom;
            let max_sy = if is_poster {
                (0.78 - win_h).max(0.0)
            } else {
                (1.0 - win_h).max(0.0)
            };
            for sx in linspace(0.0, (1.0 - win_w).max(0.0), 9) {
                for sy in linspace(0.0, max_sy, 9) {
                    let win_x0 = (sx * sw as f64).round() as usize;
                    let win_x1 = ((sx + win_w) * sw as f64)
                        .round()
                        .clamp((win_x0 + 1) as f64, sw as f64)
                        as usize;
                    let win_y0 = (sy * sh as f64).round() as usize;
                    let win_y1 = ((sy + win_h) * sh as f64)
                        .round()
                        .clamp((win_y0 + 1) as f64, sh as f64)
                        as usize;

                    let mut sum_sweet = 0.0f64;
                    let mut sum_rim = 0.0f64;
                    let pw = (win_x1 - win_x0).max(1) as f64;
                    let ph = (win_y1 - win_y0).max(1) as f64;
                    for gr in 0..GRID_H {
                        let py = win_y0 + ((gr as f64 + 0.5) * ph / GRID_H as f64) as usize;
                        let py = py.min(sh_u - 1);
                        for gc in 0..GRID_W {
                            let px = win_x0 + ((gc as f64 + 0.5) * pw / GRID_W as f64) as usize;
                            let px = px.min(sw_u - 1);
                            let s_val = f64::from(sal[py * sw_u + px]);
                            let gi = gr * GRID_W + gc;
                            sum_sweet += s_val * f64::from(grids.sweet_m[gi]);
                            sum_rim += s_val * f64::from(grids.rim_m[gi]);
                        }
                    }
                    let mean_sweet = sum_sweet / grids.sweet_total;
                    let mean_rim = sum_rim / grids.sweet_total;
                    let score = mean_sweet - 0.45 * mean_rim - 0.08 * (zoom - 1.0) - 0.06 * sy;
                    if score > best_score {
                        best_score = score;
                        best_box = (sx, sy, sx + win_w, sy + win_h);
                    }
                }
            }
        }
    }

    let _ = (crop_resize_rgba, &grids.raw_m);
    EyePlacement {
        crop_box: best_box,
        has_face,
        head_vis,
        head_clipped,
    }
}
