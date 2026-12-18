//! Style 3: `404` (NotFound) — cut-out "404" digits with face-aligned luminous fills and VHS
//! glitch.

use image::GrayImage;
use image::Rgba;
use image::RgbaImage;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;

use crate::canvas::Canvas2d;
use crate::filter::adjust_contrast;
use crate::filter::luminous;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::paste_luma;
use crate::gfx::rgba_new;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::smooth;
use crate::text::draw_text_luma;
use crate::text::layout::TextAlign;
use crate::text::text_vertical_ink;
use crate::text::tracked_width;
use crate::warp::Resample;
use crate::warp::resize_luma;

const TEXT: &str = "404";
const BEATS: usize = 4;
const HOLD: f64 = 0.38;
const OUT: f64 = 0.2;
const FULL: f64 = 0.3;
const DIGIT_HEIGHT: f64 = 0.5;
const WASH_X: f64 = 0.92;
const WASH_Y: f64 = 1.5;

pub struct NotFound {
    w: u32,
    h: u32,
    s: f64,
    beat_count: usize,
    base: Vec<f32>,
    box_rect: (usize, usize, usize, usize),
    alpha: Vec<f32>,
    white: Vec<f32>,
    fills: Vec<Vec<f32>>,
    full: Vec<Vec<f32>>,
    stills: Vec<RgbaImage>,
    full_stills: Vec<RgbaImage>,
}

impl NotFound {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let beat_count = ctx.count.clamp(1, BEATS);

        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.84,
            Some("text"),
            false,
            GHOST_WHITE,
            None,
            None,
            1.0,
            TextAlign::Center,
        );
        let digits = Self::render_digits(&ctx);
        let bbox = luma_bbox(&digits).unwrap_or((0, 0, 1, 1));
        let digit_w = bbox.2 - bbox.0;
        let digit_h = bbox.3 - bbox.1;
        let gap = f64::from(h) * 0.05;
        let top = (f64::from(h) - f64::from(digit_h) - gap - ink_h) * 0.5 + ctx.title_offset_y();

        let bc = ctx.base_color();
        let mut base_img = RgbaImage::from_pixel(w, h, Rgba([bc[0], bc[1], bc[2], 255]));
        composite_at(
            &mut base_img,
            &block,
            f64::from(w) * 0.08 - margin,
            top + f64::from(digit_h) + gap - margin,
        );
        let base = rgba_to_rgb_f32(&base_img);

        let bx0 = ((f64::from(w) - f64::from(digit_w)) * 0.5).round() as usize;
        let by0 = top.round().max(0.0) as usize;
        let bx1 = (bx0 + digit_w as usize).min(w as usize);
        let by1 = (by0 + digit_h as usize).min(h as usize);
        let box_rect = (bx0, by0, bx1, by1);

        let mut placed = GrayImage::new(w, h);
        let cropped_digits =
            image::imageops::crop_imm(&digits, bbox.0, bbox.1, digit_w, digit_h).to_image();
        paste_luma(&mut placed, &cropped_digits, bx0 as i64, by0 as i64);
        let alpha: Vec<f32> = placed
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();

        let bw = bx1.saturating_sub(bx0).max(1);
        let bh = by1.saturating_sub(by0).max(1);
        let wash = Self::wash(bw, bh);
        let step = (bw / 96).max(1);
        let cols = (0..bw).step_by(step).count();
        let rows = (0..bh).step_by(step).count();
        let mut visible = Vec::with_capacity(cols * rows);
        for ry in (0..bh).step_by(step) {
            let gy = by0 + ry;
            for rx in (0..bw).step_by(step) {
                let gx = bx0 + rx;
                visible.push(alpha[gy * (w as usize) + gx] * wash[ry * bw + rx]);
            }
        }

        let white_rgb = [
            f32::from(GHOST_WHITE[0]),
            f32::from(GHOST_WHITE[1]),
            f32::from(GHOST_WHITE[2]),
        ];
        let mut white = vec![0.0f32; (w * h * 3) as usize];
        for px in white.as_chunks_mut::<3>().0 {
            px.copy_from_slice(&white_rgb);
        }

        let mut fills = Vec::with_capacity(beat_count);
        let mut full = Vec::with_capacity(beat_count);
        let mut stills = Vec::with_capacity(beat_count);
        let mut full_stills = Vec::with_capacity(beat_count);

        for index in 0..beat_count {
            let placed_img =
                ctx.picture(index)
                    .placed((bw as u32, bh as u32), &visible, cols, rows, true);
            let art = luminous(&placed_img, 150.0, 46.0, 1.3);
            let art_f32 = rgba_to_rgb_f32(&art);

            let mut fill = white.clone();
            for ry in 0..bh {
                let gy = by0 + ry;
                for rx in 0..bw {
                    let gx = bx0 + rx;
                    let wv = wash[ry * bw + rx];
                    let dst = (gy * (w as usize) + gx) * 3;
                    let src = (ry * bw + rx) * 3;
                    for c in 0..3 {
                        fill[dst + c] = white_rgb[c] + (art_f32[src + c] - white_rgb[c]) * wv;
                    }
                }
            }

            let mut still = rgba_new(w, h);
            let s_raw = still.as_mut();
            for (i, &a) in alpha.iter().enumerate().take((w * h) as usize) {
                let d = i * 4;
                let s3 = i * 3;
                s_raw[d] = (base[s3] + (fill[s3] - base[s3]) * a).clamp(0.0, 255.0) as u8;
                s_raw[d + 1] =
                    (base[s3 + 1] + (fill[s3 + 1] - base[s3 + 1]) * a).clamp(0.0, 255.0) as u8;
                s_raw[d + 2] =
                    (base[s3 + 2] + (fill[s3 + 2] - base[s3 + 2]) * a).clamp(0.0, 255.0) as u8;
                s_raw[d + 3] = 255;
            }
            stills.push(still);
            fills.push(fill);

            let full_img = adjust_contrast(&ctx.fit(index, (w, h), 0.5, true), 1.05);
            full.push(rgba_to_rgb_f32(&full_img));
            full_stills.push(full_img);
        }

        Self {
            w,
            h,
            s,
            beat_count,
            base,
            box_rect,
            alpha,
            white,
            fills,
            full,
            stills,
            full_stills,
        }
    }

    fn render_digits(ctx: &CoverContext) -> GrayImage {
        let font = ctx.display_font();
        let ss = 3u32;
        let target = f64::from(ctx.h) * DIGIT_HEIGHT * f64::from(ss);
        let (top, bottom) = text_vertical_ink(font, 1000.0, TEXT);
        let mut size = target / (f64::from(bottom - top)).max(1.0) * 1000.0;
        let tracking = -0.025f64;
        let probe_w = f64::from(tracked_width(
            font,
            1000.0,
            TEXT,
            (tracking * 1000.0) as f32,
        ));
        let width = probe_w * size / 1000.0;
        size *= (f64::from(ctx.w) * 0.86 * f64::from(ss) / width.max(1.0)).min(1.0);

        let mut canvas = GrayImage::new(ctx.w * ss, ctx.h * 2 * ss);
        let baseline = (f64::from(ctx.h) * 1.5 * f64::from(ss)) as f32;
        draw_text_luma(
            &mut canvas,
            font,
            size as f32,
            TEXT,
            0.0,
            baseline,
            (tracking * size) as f32,
            255,
        );
        resize_luma(&canvas, ctx.w, ctx.h * 2, Resample::Lanczos)
    }

    fn wash(width: usize, height: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; width * height];
        let wm1 = (width.saturating_sub(1)).max(1) as f64;
        let hm1 = (height.saturating_sub(1)).max(1) as f64;
        for y in 0..height {
            let yn = -1.0 + 2.0 * (y as f64 / hm1);
            for x in 0..width {
                let xn = -1.0 + 2.0 * (x as f64 / wm1);
                let dist = ((xn / WASH_X).powi(2) + (yn / WASH_Y).powi(2)).sqrt();
                out[y * width + x] = (1.0 - smooth((dist - 0.56) / 0.44)) as f32;
            }
        }
        out
    }

    fn hold(&self, current: usize, phase: f64) -> RgbaImage {
        let mut frame = self.stills[current].clone();
        let travel = (phase * 3.0).rem_euclid(1.0);
        let y = (travel * f64::from(self.h)).round() as f32;
        let mut line = Canvas2d::new(self.w, self.h);
        line.stroke_line(
            0.0,
            y,
            self.w as f32,
            y,
            [255, 255, 255, 16],
            (2.0 * self.s).round().max(2.0) as f32,
            false,
        );
        alpha_composite(&mut frame, &line.into_rgba());
        frame
    }

    fn snow(&self, rng: &mut SmallRng) -> Vec<f32> {
        let grain = (self.h / 90).max(2) as usize;
        let w = self.w as usize;
        let h = self.h as usize;
        let rows = h / grain + 1;
        let cols = w / grain + 1;
        let mut field = vec![0.0f32; rows * cols];
        for v in &mut field {
            *v = rng.random::<f32>() * 255.0;
        }
        let mut out = vec![0.0f32; w * h * 3];
        for y in 0..h {
            let fy = y / grain;
            for x in 0..w {
                let val = field[fy * cols + (x / grain)];
                let idx = (y * w + x) * 3;
                out[idx] = val;
                out[idx + 1] = val;
                out[idx + 2] = val;
            }
        }
        out
    }

    fn bands(
        &self,
        alpha: Option<&mut [f32]>,
        rgb: &mut [f32],
        top: usize,
        bottom: usize,
        strength: f64,
        rng: &mut SmallRng,
    ) {
        let w = self.w as usize;
        let h = self.h as usize;
        let count = (2.0 + 5.0 * strength) as usize;
        let mut a_opt = alpha;
        for _ in 0..count {
            let start = rng.random_range(top..bottom.max(top + 1));
            let bh = rng.random_range((h / 90).max(1)..(h / 11).max(2));
            let shift =
                (rng.random_range(-1000..=1000) as f64 / 1000.0 * w as f64 * 0.07 * strength)
                    as isize;
            let end = h.min(start + bh);
            if shift == 0 {
                continue;
            }
            for y in start..end {
                roll_row_rgb(&mut rgb[y * w * 3..(y + 1) * w * 3], w, shift);
                if let Some(ref mut a) = a_opt {
                    roll_row_f32(&mut a[y * w..(y + 1) * w], shift);
                }
            }
        }
    }

    fn glitch(&self, fill: &[f32], strength: f64, rng: &mut SmallRng, dim: f32) -> RgbaImage {
        let w = self.w as usize;
        let h = self.h as usize;
        let jump = (rng.random_range(-1..=1) as f64 * h as f64 * 0.012 * strength).round() as isize;

        let mut alpha = roll_rows_f32(&self.alpha, w, h, jump);
        let mut layer = roll_rows_rgb(fill, w, h, jump);
        self.bands(
            Some(&mut alpha),
            &mut layer,
            self.box_rect.1,
            self.box_rect.3,
            strength,
            rng,
        );

        if rng.random::<f64>() < 0.5 * strength {
            let step = (h / 60).max(2);
            for y in (0..h).step_by(step) {
                for x in 0..w {
                    alpha[y * w + x] *= 0.35;
                }
            }
        }
        for a in &mut alpha {
            *a *= dim;
        }

        let split = (w as f64 * 0.011 * strength).round() as isize;
        let mut out = rgba_new(self.w, self.h);
        let raw = out.as_mut();
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let i = row + x;
                let s3 = i * 3;
                let d4 = i * 4;
                let rx = ((x as isize - split).rem_euclid(w as isize)) as usize;
                let bx = ((x as isize + split).rem_euclid(w as isize)) as usize;
                let ar = alpha[row + rx];
                let ag = alpha[i];
                let ab = alpha[row + bx];
                raw[d4] =
                    (self.base[s3] + (layer[s3] - self.base[s3]) * ar).clamp(0.0, 255.0) as u8;
                raw[d4 + 1] = (self.base[s3 + 1] + (layer[s3 + 1] - self.base[s3 + 1]) * ag)
                    .clamp(0.0, 255.0) as u8;
                raw[d4 + 2] = (self.base[s3 + 2] + (layer[s3 + 2] - self.base[s3 + 2]) * ab)
                    .clamp(0.0, 255.0) as u8;
                raw[d4 + 3] = 255;
            }
        }
        out
    }

    fn glitch_screen(&self, picture: &[f32], strength: f64, rng: &mut SmallRng) -> RgbaImage {
        let w = self.w as usize;
        let h = self.h as usize;
        let jump = (rng.random_range(-1..=1) as f64 * h as f64 * 0.02 * strength).round() as isize;
        let mut layer = roll_rows_rgb(picture, w, h, jump);
        self.bands(None, &mut layer, 0, h, strength, rng);
        let split = (w as f64 * 0.012 * strength).round() as isize;
        let scan = rng.random::<f64>() < 0.6 * strength;
        let step = (h / 60).max(2);

        let mut out = rgba_new(self.w, self.h);
        let raw = out.as_mut();
        for y in 0..h {
            let row = y * w;
            let mul = if scan && y % step == 0 {
                0.45f32
            } else {
                1.0f32
            };
            for x in 0..w {
                let rx = ((x as isize - split).rem_euclid(w as isize)) as usize;
                let bx = ((x as isize + split).rem_euclid(w as isize)) as usize;
                let d4 = (row + x) * 4;
                raw[d4] = (layer[(row + rx) * 3] * mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 1] = (layer[(row + x) * 3 + 1] * mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 2] = (layer[(row + bx) * 3 + 2] * mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 3] = 255;
            }
        }
        out
    }
}

impl Cover for NotFound {
    fn frame(&self, phase: f64) -> RgbaImage {
        let position = phase.rem_euclid(1.0) * self.beat_count as f64;
        let current = (position.floor() as usize) % self.beat_count;
        let following = (current + 1) % self.beat_count;
        let local = position - position.floor();

        if local < HOLD {
            return self.hold(current, phase);
        }

        let seed = (current as u64) * 100_000 + (local * 90_000.0) as u64;
        let mut rng = SmallRng::seed_from_u64(seed);
        let roll: f64 = rng.random();

        if local < HOLD + OUT {
            let amount = (local - HOLD) / OUT;
            if amount < 0.35 {
                let dim = if roll > 0.9 { 0.4 } else { 1.0 };
                return if roll < 0.45 {
                    self.glitch(&self.fills[current], 0.55 + amount, &mut rng, dim)
                } else if roll < 0.7 {
                    self.glitch(&self.white, 0.55 + amount, &mut rng, dim)
                } else {
                    let snow = self.snow(&mut rng);
                    self.glitch(&snow, 0.55 + amount, &mut rng, dim)
                };
            }
            if amount < 0.7 {
                if roll < 0.55 {
                    return self.glitch_screen(&self.full[current], 0.9, &mut rng);
                }
                return if roll < 0.8 {
                    let snow = self.snow(&mut rng);
                    self.glitch(&snow, 0.9, &mut rng, 1.0)
                } else {
                    self.glitch(&self.white, 0.9, &mut rng, 1.0)
                };
            }
            return self.glitch_screen(
                &self.full[current],
                0.05 + (1.0 - amount) / 0.3 * 0.65,
                &mut rng,
            );
        }

        if local < HOLD + OUT + FULL {
            return self.full_stills[current].clone();
        }

        let amount = (local - HOLD - OUT - FULL) / (1.0 - HOLD - OUT - FULL);
        if amount < 0.4 {
            return self.glitch_screen(&self.full[current], 0.5 + amount, &mut rng);
        }
        if amount < 0.7 {
            return if roll < 0.7 {
                self.glitch(&self.fills[following], 0.8, &mut rng, 1.0)
            } else {
                let snow = self.snow(&mut rng);
                self.glitch(&snow, 0.8, &mut rng, 1.0)
            };
        }
        self.glitch(
            &self.fills[following],
            (1.0 - amount) / 0.3 * 0.45 + 0.02,
            &mut rng,
            1.0,
        )
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let position = phase.rem_euclid(1.0) * self.beat_count as f64;
        let current = (position.floor() as usize) % self.beat_count;
        let local = position - position.floor();
        if (HOLD + OUT..HOLD + OUT + FULL).contains(&local) {
            Some(0xF000_0000 | current as u64)
        } else {
            None
        }
    }
}

fn rgba_to_rgb_f32(img: &RgbaImage) -> Vec<f32> {
    let mut out = Vec::with_capacity((img.width() * img.height() * 3) as usize);
    for p in img.pixels() {
        out.push(f32::from(p.0[0]));
        out.push(f32::from(p.0[1]));
        out.push(f32::from(p.0[2]));
    }
    out
}

fn luma_bbox(img: &GrayImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[0] > 0 {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    any.then_some((min_x, min_y, max_x, max_y))
}

fn roll_rows_f32(src: &[f32], w: usize, h: usize, shift_y: isize) -> Vec<f32> {
    if shift_y == 0 {
        return src.to_vec();
    }
    let mut out = vec![0.0f32; src.len()];
    for y in 0..h {
        let sy = ((y as isize - shift_y).rem_euclid(h as isize)) as usize;
        out[y * w..(y + 1) * w].copy_from_slice(&src[sy * w..(sy + 1) * w]);
    }
    out
}

fn roll_rows_rgb(src: &[f32], w: usize, h: usize, shift_y: isize) -> Vec<f32> {
    if shift_y == 0 {
        return src.to_vec();
    }
    let mut out = vec![0.0f32; src.len()];
    let row_len = w * 3;
    for y in 0..h {
        let sy = ((y as isize - shift_y).rem_euclid(h as isize)) as usize;
        out[y * row_len..(y + 1) * row_len].copy_from_slice(&src[sy * row_len..(sy + 1) * row_len]);
    }
    out
}

fn roll_row_f32(row: &mut [f32], shift: isize) {
    let n = row.len();
    if n == 0 {
        return;
    }
    let s = shift.rem_euclid(n as isize) as usize;
    row.rotate_right(s);
}

fn roll_row_rgb(row: &mut [f32], w: usize, shift: isize) {
    if w == 0 {
        return;
    }
    let s = (shift.rem_euclid(w as isize) as usize) * 3;
    row.rotate_right(s);
}

#[allow(dead_code)]
fn _keep_crop_used(_: &RgbaImage) -> RgbaImage {
    crop_rgba(&rgba_new(1, 1), 0, 0, 1, 1)
}
