//! Style 16: `窥视` (GazeVeins) — abyssal eye aperture, recursive blood vessels, and scratched
//! title.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Mutex;

use image::GrayImage;
use image::RgbaImage;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;

use super::lerp;
use crate::canvas::Canvas2d;
use crate::filter::adjust_contrast;
use crate::filter::gaussian_blur_luma;
use crate::gfx::alpha_bbox;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::get_alpha;
use crate::gfx::paste_luma;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_new;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::beats;
use crate::styles::clamp01;
use crate::styles::ease_in_out;
use crate::styles::ease_out;
use crate::styles::smooth;
use crate::text::layout::TextAlign;
use crate::vision::eye::EYE_BOX_FRAC;
use crate::vision::eye::EYE_CX;
use crate::vision::eye::EYE_CY;
use crate::vision::eye::EYE_POW;
use crate::vision::eye::EYE_RX;
use crate::vision::eye::EYE_RY;
use crate::warp::Resample;
use crate::warp::bilinear_warp;
use crate::warp::resize_luma;

fn sample_norm(rng: &mut SmallRng) -> f32 {
    let u1 = rng.random::<f32>().max(1e-6);
    let u2 = rng.random::<f32>();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
}

fn render_veins_scratched_title(ctx: &CoverContext, seed: u64) -> RgbaImage {
    let w = ctx.w;
    let h = ctx.h;
    let s = ctx.s;
    let mut rng = SmallRng::seed_from_u64(seed);
    let has_sub = ctx.has_sub();

    let (block, _, _) = ctx.title_block(
        f64::from(w) * 0.56,
        Some("text"),
        false,
        [255, 255, 255],
        Some([255, 255, 255]),
        None,
        1.0,
        TextAlign::Center,
    );
    let Some(bb) = alpha_bbox(&block) else {
        return rgba_new(w, h);
    };
    let mut crop_a = get_alpha(&crop_rgba(&block, bb.0, bb.1, bb.2, bb.3));
    let mut cw = crop_a.width();
    let mut ch = crop_a.height();
    let max_ch = (f64::from(h) * 0.258).round().max(16.0) as u32;
    if ch > max_ch {
        let ratio = f64::from(max_ch) / f64::from(ch);
        cw = ((f64::from(cw) * ratio).round() as u32).max(8);
        ch = ((f64::from(ch) * ratio).round() as u32).max(8);
        crop_a = resize_luma(&crop_a, cw, ch, Resample::Lanczos);
    }

    let pad_x = (48.0 * s).round().max(12.0) as u32;
    let pad_top = (22.0 * s).round().max(6.0) as u32;
    let pad_bot = (46.0 * s).round().max(10.0) as u32;
    let tw = cw + pad_x * 2;
    let th = ch + pad_top + pad_bot;

    let mut mask_im = GrayImage::new(tw, th);
    paste_luma(&mut mask_im, &crop_a, i64::from(pad_x), i64::from(pad_top));
    let n = (tw * th) as usize;
    let base_m: Vec<f32> = mask_im
        .as_raw()
        .iter()
        .map(|&v| f32::from(v) / 255.0)
        .collect();

    // Detect main/sub split row.
    let (mut sub_y0, mut sub_y1, mut sub_x0, mut sub_x1) = (
        th as usize,
        th as usize,
        pad_x as usize,
        (pad_x + cw) as usize,
    );
    let split_y: f32 = if has_sub {
        let mut row_ink = vec![false; th as usize];
        for r in 0..th as usize {
            row_ink[r] = base_m[r * tw as usize..(r + 1) * tw as usize]
                .iter()
                .any(|&v| v > 0.08);
        }
        let search_lo = pad_top as usize + (ch as f32 * 0.45) as usize;
        let search_hi = (pad_top as usize + (ch as f32 * 0.92) as usize).min(th as usize);
        let gap_rows: Vec<usize> = (search_lo..search_hi).filter(|&r| !row_ink[r]).collect();
        let sy = if !gap_rows.is_empty() {
            gap_rows[gap_rows.len() / 2] as f32
        } else {
            pad_top as f32 + ch as f32 * 0.75
        };
        let sub_rows: Vec<usize> = (sy as usize..th as usize).filter(|&r| row_ink[r]).collect();
        if let Some(&first_r) = sub_rows.first()
            && let Some(&last_r) = sub_rows.last()
        {
            sub_y0 = first_r;
            sub_y1 = last_r + 1;
            let mut min_c = tw as usize;
            let mut max_c = 0usize;
            for c in 0..tw as usize {
                if (sub_y0..sub_y1).any(|r| base_m[r * tw as usize + c] > 0.08) {
                    min_c = min_c.min(c);
                    max_c = max_c.max(c + 1);
                }
            }
            if max_c > min_c {
                sub_x0 = min_c;
                sub_x1 = max_c;
            }
        }
        sy
    } else {
        th as f32 + 10.0
    };

    let sf = s.max(0.25) as f32;
    let amp_x = (2.3 * s).max(0.8) as f32;
    let amp_y = (1.8 * s).max(0.6) as f32;
    let slashes = [
        (0.26f32, 0.34f32, -0.34f32, 1.0f32),
        (0.56f32, 0.40f32, -0.29f32, 0.9f32),
        (0.78f32, 0.32f32, -0.36f32, 0.85f32),
    ];
    let sl_w = (1.75 * s).max(0.8) as f32;
    let main_cx0 = pad_x as f32;
    let main_cw = cw as f32;

    let mut is_sub = vec![0.0f32; n];
    let mut sx_arr = vec![0.0f32; n];
    let mut sy_arr = vec![0.0f32; n];
    let mut carve_cut = vec![0.0f32; n];
    let mut slash_blood = vec![0.0f32; n];

    for y in 0..th as usize {
        let yf = y as f32;
        let sub_w = if has_sub {
            smooth(f64::from(yf - split_y) / (2.5 * s).max(1.0)) as f32
        } else {
            0.0
        };
        let warp_scale = (1.0 - sub_w) + 0.24 * sub_w;
        for x in 0..tw as usize {
            let xf = x as f32;
            let idx = y * tw as usize + x;
            is_sub[idx] = sub_w;

            let raw_dx = (yf * (0.32 / sf) + 0.7).sin() * amp_x * 0.55
                + (yf * (0.78 / sf) - xf * (0.12 / sf)).cos() * amp_x * 0.45;
            let raw_dy = (xf * (0.45 / sf) + 1.4).sin() * amp_y * 0.55;
            let mut dx = raw_dx * warp_scale;
            let dy = raw_dy * warp_scale;

            let mut cc = 0.0f32;
            let mut sb = 0.0f32;
            for &(fx, fy, slope, weight) in &slashes {
                let sxc = main_cx0 + main_cw * fx;
                let syc = pad_top as f32 + ch as f32 * fy;
                let lv = (yf - syc) - (xf - sxc) * slope;
                let in_seg = (-(((xf - sxc) / (main_cw * 0.24)).powi(2))).exp() * (1.0 - sub_w);
                let cut_k = (-((lv / sl_w).powi(2))).exp() * in_seg * weight;
                cc = cc.max(cut_k * 0.78);
                sb = sb.max((-((lv / (sl_w * 2.2)).powi(2))).exp() * in_seg * weight);
                dx += (lv / (3.0 * s as f32).max(1.2)).tanh()
                    * (1.6 * s as f32).max(0.6)
                    * in_seg
                    * 0.45;
            }
            carve_cut[idx] = cc;
            slash_blood[idx] = sb;
            sx_arr[idx] = (xf + dx).clamp(0.0, tw as f32 - 1.001);
            sy_arr[idx] = (yf + dy).clamp(0.0, th as f32 - 1.001);
        }
    }

    let mut base_rgba = rgba_new(tw, th);
    for (p, &a) in base_rgba.pixels_mut().zip(base_m.iter()) {
        p.0 = [255, 255, 255, (a * 255.0).round() as u8];
    }
    let warped_img = bilinear_warp(&base_rgba, &sx_arr, &sy_arr);
    let warped: Vec<f32> = warped_img
        .pixels()
        .map(|p| f32::from(p.0[3]) / 255.0)
        .collect();

    let fine_raw: Vec<u8> = (0..n)
        .map(|_| (rng.random::<f32>() * 255.0) as u8)
        .collect();
    let scratch_gray = gaussian_blur_luma(
        &GrayImage::from_raw(tw, th, fine_raw).expect("fine"),
        (0.9 * s).max(0.6) as f32,
    );
    let col_raw_1d: Vec<u8> = (0..tw)
        .map(|_| (rng.random::<f32>() * 255.0) as u8)
        .collect();
    let mut col_4 = Vec::with_capacity((tw * 4) as usize);
    for _ in 0..4 {
        col_4.extend_from_slice(&col_raw_1d);
    }
    let col_blur = gaussian_blur_luma(
        &GrayImage::from_raw(tw, 4, col_4).expect("col4"),
        (0.8 * s).max(0.5) as f32,
    );
    let col_streaks: Vec<f32> = col_blur.as_raw()[tw as usize..tw as usize * 2]
        .iter()
        .map(|&v| f32::from(v) / 255.0)
        .collect();
    let scratch_tex: Vec<f32> = scratch_gray
        .as_raw()
        .iter()
        .map(|&v| f32::from(v) / 255.0)
        .collect();

    let mut carved_a = vec![0.0f32; n];
    for y in 0..th as usize {
        for (x, &cs_val) in col_streaks.iter().enumerate().take(tw as usize) {
            let i = y * tw as usize + x;
            let erode = (0.86 + 0.14 * scratch_tex[i]) * (0.84 + 0.16 * cs_val);
            let main_c = warped[i]
                * (1.0 - carve_cut[i] * 0.68)
                * (0.78 + 0.22 * smooth(f64::from(erode - 0.82) / 0.14) as f32);
            let mut sub_c =
                warped[i] * (0.92 + 0.08 * smooth(f64::from(erode - 0.76) / 0.18) as f32);
            if s < 0.6 {
                sub_c = sub_c.clamp(0.0, 1.0).powf(0.86);
            }
            carved_a[i] = (main_c * (1.0 - is_sub[i]) + sub_c * is_sub[i]).clamp(0.0, 1.0);
        }
    }

    // 9 polygonal nail drip tails below main title.
    let main_bot_limit = if has_sub {
        ((split_y - (4.0 * s).round().max(2.0) as f32) as usize)
            .min(pad_top as usize + (ch as f32 * 0.70) as usize)
    } else {
        (pad_top + ch) as usize
    };
    let mut tail_c = Canvas2d::new(tw, th);
    let cols_with_ink: Vec<usize> = (0..tw as usize)
        .filter(|&c| {
            (pad_top as usize..main_bot_limit.max(pad_top as usize + 2).min(th as usize))
                .any(|r| warped[r * tw as usize + c] > 0.65)
        })
        .collect();
    if cols_with_ink.len() > 12 {
        for k in 0..9usize {
            let pick_idx = 2 + k * (cols_with_ink.len() - 5) / 8;
            let px_c = cols_with_ink[pick_idx] as f32;
            let mut y_bot = None;
            for r in pad_top as usize..main_bot_limit.max(pad_top as usize + 2).min(th as usize) {
                if warped[r * tw as usize + px_c as usize] > 0.55 {
                    y_bot = Some(r as f32);
                }
            }
            let Some(yb) = y_bot else {
                continue;
            };
            let mut tail_len = rng.random_range(10.0f32..24.0f32)
                * s as f32
                * if k % 2 == 0 { 1.15 } else { 0.72 };
            if has_sub {
                tail_len = tail_len.min((sub_y0 as f32 - yb - 3.0 * s as f32).max(4.0 * s as f32));
            }
            let slant = rng.random_range(-3.5f32..2.2f32) * s as f32;
            let w_root = (rng.random_range(1.4f32..2.8f32) * s as f32).max(0.9);
            let alpha = rng.random_range(165.0f32..230.0f32).round() as u8;
            tail_c.fill_polygon(
                &[
                    (px_c - w_root, yb - 1.0),
                    (px_c + w_root, yb - 1.0),
                    (px_c + slant, yb + tail_len),
                ],
                [255, 255, 255, alpha],
            );
        }
    }
    let tail_gray = tail_c.into_alpha();
    let tail_a: Vec<f32> = tail_gray
        .as_raw()
        .iter()
        .map(|&v| f32::from(v) / 255.0)
        .collect();

    let mut final_a = vec![0.0f32; n];
    let mut fg_im = rgba_new(tw, th);
    for y in 0..th as usize {
        for (x, &cs) in col_streaks.iter().enumerate().take(tw as usize) {
            let i = y * tw as usize + x;
            final_a[i] = carved_a[i].max(tail_a[i] * 0.85).clamp(0.0, 1.0);
            let st = scratch_tex[i];
            let bv = 232.0 - 38.0 * (1.0 - st) - 24.0 * (1.0 - cs);
            let mr = bv * 1.01;
            let mg = bv * 0.98;
            let mb = bv * 0.93;
            let sw = is_sub[i];
            let (mut r, mut g, mut b) = if has_sub {
                let sr = 242.0 - 18.0 * (1.0 - st);
                let sg = 146.0 + 24.0 * st;
                let sb_c = 134.0 + 22.0 * st;
                (
                    mr * (1.0 - sw) + sr * sw,
                    mg * (1.0 - sw) + sg * sw,
                    mb * (1.0 - sw) + sb_c * sw,
                )
            } else {
                (mr, mg, mb)
            };
            let bm = (slash_blood[i] * 0.78 + tail_a[i] * 0.55).clamp(0.0, 0.85) * (1.0 - sw);
            r = r * (1.0 - bm) + 154.0 * bm;
            g = g * (1.0 - bm) + 24.0 * bm;
            b = b * (1.0 - bm) + 20.0 * bm;
            fg_im.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    r.clamp(0.0, 255.0) as u8,
                    g.clamp(0.0, 255.0) as u8,
                    b.clamp(0.0, 255.0) as u8,
                    (final_a[i] * 255.0).clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }

    let mut sh_im = rgba_new(tw, th);
    if has_sub && sub_y1 > sub_y0 {
        let sub_cy = 0.5 * (sub_y0 + sub_y1) as f64;
        let sub_cx = 0.5 * (sub_x0 + sub_x1) as f64;
        let sub_w = ((sub_x1 - sub_x0) as f64).max(20.0);
        let sub_h = ((sub_y1 - sub_y0) as f64).max(8.0);
        let rx_void = sub_w * 0.72 + 26.0 * s;
        let ry_void = sub_h * 1.15 + 14.0 * s;
        let mut void_im = rgba_new(tw, th);
        for y in 0..th as usize {
            for x in 0..tw as usize {
                let k = (-((((x as f64 - sub_cx) / rx_void).powi(2)
                    + ((y as f64 - sub_cy) / ry_void).powi(2))
                    * 1.45))
                    .exp();
                void_im.put_pixel(
                    x as u32,
                    y as u32,
                    image::Rgba([5, 2, 3, (k * 255.0 * 0.88).clamp(0.0, 255.0) as u8]),
                );
            }
        }
        alpha_composite(&mut sh_im, &void_im);
    }

    let sh_mask_raw: Vec<u8> = final_a
        .iter()
        .map(|&a| (a * 225.0).clamp(0.0, 255.0) as u8)
        .collect();
    let sh_blur = gaussian_blur_luma(
        &GrayImage::from_raw(tw, th, sh_mask_raw).expect("sh"),
        (5.2 * s).max(2.0) as f32,
    );
    let mut sh_dark = rgba_filled(tw, th, [8, 2, 2, 255]);
    put_alpha(&mut sh_dark, &sh_blur);
    composite_at(&mut sh_im, &sh_dark, 0.0, (2.2 * s).round().max(1.0));

    if has_sub {
        let sub_mask_raw: Vec<u8> = final_a
            .iter()
            .zip(is_sub.iter())
            .map(|(&a, &sw)| (a * sw * 235.0).clamp(0.0, 255.0) as u8)
            .collect();
        let sub_blur = gaussian_blur_luma(
            &GrayImage::from_raw(tw, th, sub_mask_raw).expect("subsh"),
            (1.8 * s).max(0.8) as f32,
        );
        let mut sub_tight = rgba_filled(tw, th, [4, 1, 1, 255]);
        put_alpha(&mut sub_tight, &sub_blur);
        composite_at(&mut sh_im, &sub_tight, 0.0, (1.0 * s).round().max(1.0));
    }
    alpha_composite(&mut sh_im, &fg_im);

    let hf = f64::from(h);
    let target_y =
        hf * 0.835 - (f64::from(ch) * 0.5 + f64::from(pad_top)) + ctx.title_offset_y() * 0.35;
    let min_y = hf * 0.692 - f64::from(pad_top);
    let max_y = hf - (hf * 0.025).round().max(4.0) - f64::from(pad_top + ch);
    let paste_y = target_y.clamp(min_y, min_y.max(max_y));

    let mut out = rgba_new(w, h);
    composite_at(
        &mut out,
        &sh_im,
        (f64::from(w) - f64::from(tw)) * 0.5,
        paste_y,
    );
    out
}

pub struct GazeVeins {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    cy: f64,
    eye_ry_max: f64,
    nx: Vec<f32>,
    dy: Vec<f32>,
    abyss_arr: Vec<[f32; 3]>,
    frames_arr: Vec<Vec<[u8; 3]>>,
    vein_core: Vec<f32>,
    vein_halo: Vec<f32>,
    lid_vein_core: Vec<f32>,
    lid_vein_halo: Vec<f32>,
    rad_from_eye: Vec<f32>,
    inside_x: Vec<bool>,
    arch: Vec<f32>,
    title_layer: RgbaImage,
    rest_cache: Mutex<HashMap<usize, RgbaImage>>,
}

impl GazeVeins {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let wf = f64::from(w);
        let hf = f64::from(h);
        let cx = wf * EYE_CX;
        let cy = hf * EYE_CY;
        let eye_rx = wf * EYE_RX;
        let eye_ry_max = hf * EYE_RY;

        let n = (w * h) as usize;
        let mut nx = vec![0.0f32; n];
        let mut dy = vec![0.0f32; n];
        let mut abyss_arr = vec![[0.0f32; 3]; n];
        let mut rad_from_eye = vec![0.0f32; n];
        let mut inside_x = vec![false; n];
        let mut arch = vec![0.0f32; n];

        let mut rng = SmallRng::seed_from_u64(1337);
        for y in 0..h as usize {
            let yf = y as f64;
            let dyy = yf - cy;
            for x in 0..w as usize {
                let xf = x as f64;
                let idx = y * w as usize + x;
                let nxx = (xf - cx) / eye_rx.max(1.0);
                nx[idx] = nxx as f32;
                dy[idx] = dyy as f32;
                inside_x[idx] = nxx.abs() < 1.0;
                arch[idx] = (1.0 - nxx * nxx).max(0.0).powf(EYE_POW) as f32;

                let r_abyss = ((nxx * 0.82).powi(2) + (dyy / (hf * 0.54)).powi(2)).sqrt();
                let ember = (-((r_abyss / 0.90).powi(2))).exp() * 18.0;
                let grain = f64::from(sample_norm(&mut rng)) * 2.2;
                abyss_arr[idx] = [
                    (6.0 + ember * 1.45 + grain).clamp(0.0, 255.0) as f32,
                    (4.5 + ember * 0.24 + grain).clamp(0.0, 255.0) as f32,
                    (5.5 + ember * 0.26 + grain).clamp(0.0, 255.0) as f32,
                ];
                rad_from_eye[idx] = (((xf - cx) / (wf * 0.55)).powi(2)
                    + ((yf - cy) / (hf * 0.55)).powi(2))
                .sqrt() as f32;
            }
        }

        let ex0 = ((EYE_BOX_FRAC.0 * wf).round() as u32).min(w);
        let ey0 = ((EYE_BOX_FRAC.1 * hf).round() as u32).min(h);
        let ex1 = ((EYE_BOX_FRAC.2 * wf).round() as u32).min(w);
        let ey1 = ((EYE_BOX_FRAC.3 * hf).round() as u32).min(h);
        let eye_w = ex1.saturating_sub(ex0).max(2);
        let eye_h = ey1.saturating_sub(ey0).max(2);
        let eye_aspect = f64::from(eye_w) / f64::from(eye_h);

        let mut frames_arr = Vec::with_capacity(count);
        for i in 0..count {
            let pic = ctx.picture(i);
            let mut src = pic.pick(eye_aspect, true);
            let mut best_fit = src.best_eye_window(eye_aspect);
            if pic.sources.len() > 1
                && (!best_fit.has_face || best_fit.head_clipped || best_fit.head_vis < 0.85)
            {
                for alt_src in &pic.sources {
                    if std::sync::Arc::ptr_eq(alt_src, src) {
                        continue;
                    }
                    let alt_fit = alt_src.best_eye_window(eye_aspect);
                    if alt_fit.has_face
                        && !alt_fit.head_clipped
                        && alt_fit.head_vis > best_fit.head_vis + 0.12
                    {
                        src = alt_src;
                        best_fit = alt_fit;
                        break;
                    }
                }
            }
            let eye_crop = adjust_contrast(
                &src.crop_resize(best_fit.crop_box, eye_w, eye_h, Resample::Lanczos),
                1.10,
            );
            let mut full_frame = rgba_filled(w, h, [6, 4, 5, 255]);
            composite_at(&mut full_frame, &eye_crop, f64::from(ex0), f64::from(ey0));
            let arr: Vec<[u8; 3]> = full_frame
                .pixels()
                .map(|p| [p.0[0], p.0[1], p.0[2]])
                .collect();
            frames_arr.push(arr);
        }

        let ss = 2u32;
        let w2 = w * ss;
        let h2 = h * ss;
        let mut rng_v = SmallRng::seed_from_u64(702);

        #[allow(clippy::too_many_arguments)]
        fn grow_branch(
            canvas: &mut Canvas2d,
            rng: &mut SmallRng,
            s: f64,
            ss: f64,
            x: f64,
            y: f64,
            ang: f64,
            length: f64,
            width: f64,
            depth: i32,
            fork_prob: f64,
            alpha_scale: f64,
        ) {
            if depth <= 0 || length < 7.0 * s * ss || width < 0.65 {
                return;
            }
            let segs = ((length / (16.0 * s * ss)) as usize).max(4);
            let mut cx_b = x;
            let mut cy_b = y;
            let mut cur_ang = ang;
            for k in 0..segs {
                let u = k as f64 / segs as f64;
                cur_ang += rng.random_range(-0.34..0.34);
                let step_l = length / segs as f64;
                let nx_b = cx_b + cur_ang.cos() * step_l;
                let ny_b = cy_b + cur_ang.sin() * step_l;
                let w_now = (width * (1.0 - 0.54 * u)).round().max(1.0) as f32;
                let a_now =
                    (200.0 * alpha_scale * (1.0 - 0.32 * u) * (0.55 + 0.45 * depth as f64 / 3.0))
                        .round()
                        .clamp(28.0, 240.0) as u8;
                canvas.stroke_line(
                    cx_b as f32,
                    cy_b as f32,
                    nx_b as f32,
                    ny_b as f32,
                    [255, 255, 255, a_now],
                    w_now,
                    true,
                );
                if k > 0 && k + 1 < segs && rng.random::<f64>() < fork_prob {
                    let sign = if rng.random::<f64>() < 0.5 { 1.0 } else { -1.0 };
                    let da = rng.random_range(0.32..0.74);
                    let dl = rng.random_range(0.46..0.74);
                    grow_branch(
                        canvas,
                        rng,
                        s,
                        ss,
                        nx_b,
                        ny_b,
                        cur_ang + sign * da,
                        length * dl,
                        width * 0.64,
                        depth - 1,
                        fork_prob,
                        alpha_scale,
                    );
                }
                cx_b = nx_b;
                cy_b = ny_b;
            }
        }

        let mut vein_c = Canvas2d::new(w2, h2);
        let origins = [
            (0.09, 0.385, PI + 0.16, 0.24, 5.2),
            (0.09, 0.385, PI - 0.40, 0.26, 5.2),
            (0.11, 0.345, PI + 0.74, 0.28, 5.0),
            (0.11, 0.435, PI - 0.82, 0.28, 5.0),
            (0.91, 0.385, -0.16, 0.24, 5.2),
            (0.91, 0.385, 0.40, 0.26, 5.2),
            (0.89, 0.345, -0.74, 0.28, 5.0),
            (0.89, 0.435, 0.78, 0.28, 5.0),
            (0.19, 0.59, 2.35, 0.27, 5.0),
            (0.26, 0.64, 2.12, 0.22, 4.6),
            (0.74, 0.64, 1.02, 0.22, 4.6),
            (0.81, 0.59, 0.75, 0.27, 5.0),
            (0.18, 0.21, -2.38, 0.24, 4.8),
            (0.27, 0.14, -2.10, 0.20, 4.4),
            (0.73, 0.14, -1.04, 0.20, 4.4),
            (0.82, 0.21, -0.76, 0.24, 4.8),
            (0.08, 0.00, 0.82, 0.22, 4.6),
            (0.22, 0.00, 1.15, 0.19, 4.2),
            (0.37, 0.00, 1.42, 0.16, 3.8),
            (0.50, 0.00, 1.58, 0.15, 3.8),
            (0.63, 0.00, 1.72, 0.16, 3.8),
            (0.78, 0.00, 1.98, 0.19, 4.2),
            (0.92, 0.00, 2.32, 0.22, 4.6),
        ];
        for (ox, oy, oang, olen, w_px) in origins {
            grow_branch(
                &mut vein_c,
                &mut rng_v,
                s,
                f64::from(ss),
                ox * f64::from(w2),
                oy * f64::from(h2),
                oang,
                olen * f64::from(w2),
                (w_px * s * f64::from(ss)).max(1.9),
                3,
                0.46,
                0.96,
            );
        }
        let vein_im = resize_luma(&vein_c.into_alpha(), w, h, Resample::Lanczos);
        let vein_glow = gaussian_blur_luma(&vein_im, (5.2 * s).max(2.0) as f32);
        let vein_core: Vec<f32> = vein_im
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();
        let vein_halo: Vec<f32> = vein_glow
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();

        let mut lid_c = Canvas2d::new(w2, h2);
        let lid_origins = [
            (0.24, 0.03, 1.25, 0.23, 3.0),
            (0.39, 0.03, 1.48, 0.22, 2.8),
            (0.61, 0.03, 1.66, 0.22, 2.8),
            (0.76, 0.03, 1.88, 0.23, 3.0),
            (0.15, 0.28, 0.22, 0.18, 2.8),
            (0.85, 0.28, 2.92, 0.18, 2.8),
        ];
        for (ox, oy, oang, olen, w_px) in lid_origins {
            grow_branch(
                &mut lid_c,
                &mut rng_v,
                s,
                f64::from(ss),
                ox * f64::from(w2),
                oy * f64::from(h2),
                oang,
                olen * f64::from(w2),
                (w_px * s * f64::from(ss)).max(1.5),
                3,
                0.44,
                0.68,
            );
        }
        let lid_im = resize_luma(&lid_c.into_alpha(), w, h, Resample::Lanczos);
        let lid_glow = gaussian_blur_luma(&lid_im, (4.5 * s).max(1.8) as f32);
        let mut lid_vein_core: Vec<f32> = lid_im
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();
        let mut lid_vein_halo: Vec<f32> = lid_glow
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();
        for i in 0..n {
            let clear = smooth((f64::from(dy[i].abs()) - 24.0 * s) / (56.0 * s).max(16.0)) as f32;
            lid_vein_core[i] *= clear;
            lid_vein_halo[i] *= clear;
        }

        let title_layer = render_veins_scratched_title(&ctx, 666);

        Self {
            w,
            h,
            s,
            count,
            cy,
            eye_ry_max,
            nx,
            dy,
            abyss_arr,
            frames_arr,
            vein_core,
            vein_halo,
            lid_vein_core,
            lid_vein_halo,
            rad_from_eye,
            inside_x,
            arch,
            title_layer,
            rest_cache: Mutex::new(HashMap::new()),
        }
    }

    fn compose(&self, pic_arr: &[[u8; 3]], main_open: f64, pulse: f64, progress: f64) -> RgbaImage {
        let _ = self.cy;
        let s = self.s as f32;
        let wave_r = if progress > 0.0 {
            lerp(0.25, 1.05, clamp01(progress * 1.4)) as f32
        } else {
            0.0
        };
        let pulse_f = pulse as f32;
        let lid_vis = (1.0 - main_open * 0.78).clamp(0.22, 1.0) as f32;
        let ry = (self.eye_ry_max * main_open.max(0.001)) as f32;
        let mask_div = (2.8 * s).max(1.4);
        let rim_div = (34.0 * s).max(10.0);
        let lid_div = (2.6 * s).max(1.3);
        let slit_dy_div = (16.0 * s).max(4.0);

        let mut canvas = rgba_new(self.w, self.h);
        let raw = canvas.as_mut();
        for (i, &pic) in pic_arr.iter().enumerate() {
            let mut r = self.abyss_arr[i][0];
            let mut g = self.abyss_arr[i][1];
            let mut b = self.abyss_arr[i][2];

            let wave_boost =
                (-(((self.rad_from_eye[i] - wave_r) / 0.22).powi(2))).exp() * pulse_f * 0.72;
            let vh = self.vein_halo[i] * (0.36 + 0.42 * pulse_f + wave_boost * 0.4);
            let vc = self.vein_core[i] * (0.64 + 0.36 * pulse_f + wave_boost * 0.75);
            let lvh = self.lid_vein_halo[i] * lid_vis * (0.24 + 0.32 * pulse_f);
            let lvc = self.lid_vein_core[i] * lid_vis * (0.44 + 0.30 * pulse_f + wave_boost * 0.4);

            r += 118.0 * (vh + lvh) + 176.0 * (vc + lvc);
            g += 14.0 * (vh + lvh) + 24.0 * (vc + lvc);
            b += 12.0 * (vh + lvh) + 20.0 * (vc + lvc);

            let signed_d = if self.inside_x[i] {
                ry * self.arch[i] - self.dy[i].abs()
            } else {
                -100.0
            };
            let eye_mask = smooth(f64::from(signed_d / mask_div)) as f32;
            let inner_rim = (-((signed_d.max(0.0) / rim_div).powf(1.35))).exp();

            let er = f32::from(pic[0]) * (1.0 - inner_rim * 0.52) + 115.0 * (inner_rim * 0.34);
            let eg = f32::from(pic[1]) * (1.0 - inner_rim * 0.52) + 22.0 * (inner_rim * 0.34);
            let eb = f32::from(pic[2]) * (1.0 - inner_rim * 0.52) + 18.0 * (inner_rim * 0.34);

            r = r * (1.0 - eye_mask) + er * eye_mask;
            g = g * (1.0 - eye_mask) + eg * eye_mask;
            b = b * (1.0 - eye_mask) + eb * eye_mask;

            if self.inside_x[i] {
                let lg = (-((signed_d / lid_div).powi(2))).exp() * (0.50 + 0.65 * pulse_f);
                r += 204.0 * lg;
                g += 52.0 * lg;
                b += 40.0 * lg;
            }
            if pulse_f > 0.05 {
                let sh = (-(((self.dy[i] / slit_dy_div).powi(2)) + (self.nx[i] / 0.65).powi(2)))
                    .exp()
                    * pulse_f
                    * 0.58;
                r += 156.0 * sh;
                g += 24.0 * sh;
                b += 18.0 * sh;
            }

            let d4 = i * 4;
            raw[d4] = r.clamp(0.0, 255.0) as u8;
            raw[d4 + 1] = g.clamp(0.0, 255.0) as u8;
            raw[d4 + 2] = b.clamp(0.0, 255.0) as u8;
            raw[d4 + 3] = 255;
        }
        alpha_composite(&mut canvas, &self.title_layer);
        canvas
    }
}

impl Cover for GazeVeins {
    fn frame(&self, phase: f64) -> RgbaImage {
        if self.count <= 1 {
            if let Ok(guard) = self.rest_cache.lock()
                && let Some(hit) = guard.get(&0)
            {
                return hit.clone();
            }
            let img = self.compose(&self.frames_arr[0], 1.0, 0.0, 0.0);
            if let Ok(mut guard) = self.rest_cache.lock() {
                guard.insert(0, img.clone());
            }
            return img;
        }

        let (current, following, progress) = beats(phase, self.count, 0.56, |v| v);
        if progress <= 0.0 {
            if let Ok(guard) = self.rest_cache.lock()
                && let Some(hit) = guard.get(&current)
            {
                return hit.clone();
            }
            let img = self.compose(&self.frames_arr[current], 1.0, 0.0, 0.0);
            if let Ok(mut guard) = self.rest_cache.lock() {
                guard.insert(current, img.clone());
            }
            return img;
        }
        if progress < 0.36 {
            let p = ease_in_out(progress / 0.36);
            return self.compose(
                &self.frames_arr[current],
                lerp(1.0, 0.008, p),
                p * 0.60,
                progress,
            );
        }
        if progress < 0.54 {
            let p = (progress - 0.36) / 0.18;
            return self.compose(
                &self.frames_arr[following],
                0.008,
                0.60 + 0.40 * (p * PI).sin(),
                progress,
            );
        }
        let p = ease_out((progress - 0.54) / 0.46);
        let op =
            (lerp(0.008, 1.0, p) + 0.044 * (p * PI).sin() * (1.0 - p * 0.5)).clamp(0.008, 1.05);
        self.compose(&self.frames_arr[following], op, (1.0 - p) * 0.60, progress)
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        if self.count <= 1 {
            return Some(0x1000_0000);
        }
        let (current, _following, progress) = beats(phase, self.count, 0.56, |v| v);
        if progress <= 0.0 {
            Some(0x1000_0000 | current as u64)
        } else {
            None
        }
    }
}
