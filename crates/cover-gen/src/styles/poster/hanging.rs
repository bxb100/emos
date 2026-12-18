//! Style 12: `展墙` (Hanging) — continuous marquee gallery wall with vertical plaque.

use image::GrayImage;
use image::RgbaImage;

use super::apply_grain;
use super::compute_palettes;
use super::poster_image;
use super::put_poster;
use super::wall_tooth;
use crate::canvas::Canvas2d;
use crate::filter::gaussian_blur_luma;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::get_alpha;
use crate::gfx::multiply_luma;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::warp::Resample;
use crate::warp::resize_luma;

const RAIL_Y: f64 = 0.150;
const POSTER_H: f64 = 0.545;
const PITCH: f64 = 0.238;
const BOARD: f64 = 0.286;
const CORD: [f64; 6] = [0.030, 0.078, 0.048, 0.090, 0.036, 0.066];
const SCALE: [f64; 6] = [1.00, 0.88, 0.94, 0.82, 0.97, 0.90];

pub struct Hanging {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    wall: RgbaImage,
    prints: Vec<RgbaImage>,
    boards: Vec<RgbaImage>,
    titles: Vec<RgbaImage>,
    area_left: f64,
    pitch: f64,
    fade: GrayImage,
}

impl Hanging {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let wf = f64::from(w);
        let hf = f64::from(h);
        let palettes = compute_palettes(&ctx);
        let rail_y = hf * RAIL_Y;
        let field = wall_tooth((w, h), 5, 0.008, 0.005);

        let prints: Vec<RgbaImage> = (0..count)
            .map(|i| Self::build_print(&ctx, &palettes[i], i, rail_y))
            .collect();

        let base = palettes[0];
        let paper = base.tone(0.960, 0.009, 8.0);
        let mut wall = rgba_filled(w, h, [paper[0], paper[1], paper[2], 255]);
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let mut spot = vec![0.0f32; (w * h) as usize];
        let mut low_shade = vec![0.0f32; (w * h) as usize];
        for y in 0..h as usize {
            let yn = y as f64 / hm1;
            let ls = (((yn - 0.74) / 0.26).clamp(0.0, 1.0).powf(1.6) * 0.10) as f32;
            for x in 0..w as usize {
                let xn = x as f64 / wm1;
                let idx = y * w as usize + x;
                spot[idx] = ((-(((xn - 0.50) / 0.58).powi(2) + ((yn + 0.06) / 0.58).powi(2))).exp()
                    * 0.52) as f32;
                low_shade[idx] = ls;
            }
        }
        alpha_composite(&mut wall, &rgba_from_alpha([255, 255, 255], &spot, w, h));
        alpha_composite(
            &mut wall,
            &rgba_from_alpha(base.tone(0.36, 0.03, 0.0), &low_shade, w, h),
        );
        apply_grain(&mut wall, &field, 0.020, 0.014);

        let mut rail = Canvas2d::new(w, h);
        let ink = base.tone(0.20, 0.02, 0.0);
        let bar = (2.0 * s).max(1.2) as f32;
        rail.fill_rect(
            0.0,
            rail_y as f32,
            wf as f32,
            bar,
            [ink[0], ink[1], ink[2], 255],
        );
        rail.fill_rect(
            0.0,
            rail_y as f32 + bar,
            wf as f32,
            (2.2 * s).max(1.0) as f32,
            [255, 255, 255, 150],
        );
        alpha_composite(&mut wall, &rail.into_rgba());

        let board_x0 = wf * 0.045;
        let board_x1 = wf * BOARD;
        let board_y0 = hf * 0.075;
        let board_y1 = hf * 0.925;
        let block = ctx.vertical_layout((board_x1 - board_x0) - wf * 0.070, hf * 0.60, 0.16);

        let mut boards = Vec::with_capacity(count);
        let mut titles = Vec::with_capacity(count);
        for p in &palettes {
            let mut sh_c = Canvas2d::new(w, h);
            sh_c.fill_rect(
                (board_x0 + wf * 0.006) as f32,
                (board_y0 + hf * 0.012) as f32,
                ((board_x1 - board_x0) + wf * 0.004) as f32,
                (board_y1 - board_y0) as f32,
                [0, 0, 0, 46],
            );
            let sh_raw = sh_c.into_rgba();
            let sh_blurred_a = gaussian_blur_luma(&get_alpha(&sh_raw), (10.0 * s) as f32);
            let mut board = rgba_new(w, h);
            put_alpha(&mut board, &sh_blurred_a);

            let mut bd = Canvas2d::new(w, h);
            let bc = p.tone(0.985, 0.005, 8.0);
            bd.fill_rect(
                board_x0 as f32,
                board_y0 as f32,
                (board_x1 - board_x0) as f32,
                (board_y1 - board_y0) as f32,
                [bc[0], bc[1], bc[2], 255],
            );
            let rc = p.tone(0.34, 0.03, 0.0);
            let rw = (1.2 * s).max(1.0) as f32;
            bd.fill_rect(
                board_x1 as f32 - rw,
                board_y0 as f32,
                rw,
                (board_y1 - board_y0) as f32,
                [rc[0], rc[1], rc[2], 46],
            );
            alpha_composite(&mut board, &bd.into_rgba());
            boards.push(board);

            let mf = p.tone(0.125, 0.028, 0.0);
            let sf = p.tone(0.46, 0.05, 0.0);
            let layer = block.render([mf[0], mf[1], mf[2], 255], [sf[0], sf[1], sf[2], 255]);
            let mut placed = rgba_new(w, h);
            let text_x = board_x0 + wf * 0.048;
            let text_y = board_y0 + (board_y1 - board_y0 - block.height) * 0.5 - hf * 0.020;
            composite_at(&mut placed, &layer, text_x, text_y);
            let mut rule = Canvas2d::new(w, h);
            let ac = p.tone(0.64, 0.16, 0.0);
            rule.fill_rect(
                text_x as f32,
                (text_y + block.height + hf * 0.048) as f32,
                (wf * 0.062) as f32,
                (2.6 * s).max(2.0) as f32,
                [ac[0], ac[1], ac[2], 255],
            );
            alpha_composite(&mut placed, &rule.into_rgba());
            titles.push(placed);
        }

        let area_left = wf * BOARD + wf * 0.014;
        let pitch = wf * PITCH;
        let mut ramp = vec![255u8; w as usize];
        let edge = (wf * 0.075) as usize;
        for i in 0..edge.min(w as usize) {
            let t = 1.0 - i as f64 / (edge.saturating_sub(1)).max(1) as f64;
            ramp[w as usize - edge + i] = (t.powf(1.4) * 255.0).round() as u8;
        }
        let start = ((wf * (BOARD - 0.004)) as usize).min(w as usize);
        ramp[..start].fill(0);
        let rise = ((wf * 0.045) as usize).min(w as usize - start);
        for i in 0..rise {
            let t = i as f64 / (rise.saturating_sub(1)).max(1) as f64;
            ramp[start + i] = (t.powf(1.5) * 255.0).round() as u8;
        }
        let ramp_1d = GrayImage::from_raw(w, 1, ramp).expect("ramp size");
        let fade = resize_luma(&ramp_1d, w, h, Resample::Nearest);

        Self {
            w,
            h,
            s,
            count,
            wall,
            prints,
            boards,
            titles,
            area_left,
            pitch,
            fade,
        }
    }

    fn build_print(ctx: &CoverContext, p: &super::Palette, index: usize, rail_y: f64) -> RgbaImage {
        let s = ctx.s;
        let hf = f64::from(ctx.h);
        let height = hf * POSTER_H * SCALE[index % SCALE.len()];
        let width = height * 2.0 / 3.0;
        let top = rail_y + hf * CORD[index % CORD.len()];
        let x_pos = 46.0 * s;

        let lw = ((width + 104.0 * s) as u32).max(1);
        let lh = ctx.h.max(1);
        let mut layer = rgba_new(lw, lh);
        let poster = poster_image(
            ctx,
            index,
            ((width as u32).max(1), (height as u32).max(1)),
            p.tone(0.94, 0.010, 6.0),
        );
        put_poster(
            &mut layer,
            &poster,
            x_pos,
            top,
            (18.0 * s) as f32,
            0.26,
            9.0 * s,
        );

        let mut dec = Canvas2d::new(lw, lh);
        let outline_c = p.tone(0.60, 0.02, 0.0);
        dec.stroke_rounded_rect(
            x_pos as f32,
            top as f32,
            width as f32,
            height as f32,
            0.0,
            [false; 4],
            [outline_c[0], outline_c[1], outline_c[2], 110],
            (1.0 * s).round().max(1.0) as f32,
        );
        let cord_c = p.tone(0.22, 0.02, 0.0);
        let clip_c = p.tone(0.15, 0.02, 0.0);
        let clip_w = (6.2 * s).round().max(2.0);
        for cx in [x_pos + width * 0.20, x_pos + width * 0.80] {
            dec.stroke_line(
                cx as f32,
                (top - clip_w) as f32,
                cx as f32,
                (rail_y + 2.0 * s) as f32,
                [cord_c[0], cord_c[1], cord_c[2], 235],
                (1.5 * s).round().max(1.0) as f32,
                false,
            );
            dec.fill_rect(
                (cx - clip_w * 0.58) as f32,
                (top - clip_w * 1.3) as f32,
                (clip_w * 1.16) as f32,
                (clip_w * 1.8) as f32,
                [clip_c[0], clip_c[1], clip_c[2], 255],
            );
        }
        alpha_composite(&mut layer, &dec.into_rgba());
        layer
    }
}

impl Cover for Hanging {
    fn frame(&self, phase: f64) -> RgbaImage {
        let drift = phase.rem_euclid(1.0) * self.count as f64 * self.pitch;
        let step_num = (drift / self.pitch).floor();
        let base = (step_num as usize) % self.count;
        let offset = drift - step_num * self.pitch;

        let mut canvas = self.wall.clone();
        let mut band = rgba_new(self.w, self.h);
        let steps = ((f64::from(self.w) - self.area_left) / self.pitch) as isize + 3;
        for step in -1isize..steps {
            let x = self.area_left + step as f64 * self.pitch - offset;
            if x > f64::from(self.w) + 10.0 || x + self.pitch < -10.0 {
                continue;
            }
            let idx = (base as isize + step).rem_euclid(self.count as isize) as usize;
            composite_at(
                &mut band,
                &self.prints[idx],
                (x - 46.0 * self.s).floor(),
                0.0,
            );
        }
        let band_a = multiply_luma(&get_alpha(&band), &self.fade);
        put_alpha(&mut band, &band_a);
        alpha_composite(&mut canvas, &band);
        alpha_composite(&mut canvas, &self.boards[base]);
        alpha_composite(&mut canvas, &self.titles[base]);
        canvas
    }
}
