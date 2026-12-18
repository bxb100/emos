//! Style 15: `胶卷` (Filmstrip) — tilted -7.5° 35mm cellulose acetate filmstrip with punched
//! sprockets.

use std::f64::consts::PI;

use image::RgbaImage;

use crate::canvas::Canvas2d;
use crate::canvas::border_layer;
use crate::canvas::rounded_mask;
use crate::canvas::rounded_rect_mask;
use crate::filter::adjust_contrast;
use crate::filter::adjust_saturation;
use crate::filter::streak;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::drop_shadow;
use crate::gfx::get_alpha;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::subtract_luma;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::SILVER;
use crate::styles::beats;
use crate::styles::ease_in_out;
use crate::styles::smooth;
use crate::styles::sweep;
use crate::text::draw_text_rgba;
use crate::text::layout::TextAlign;
use crate::text::tracked_width;
use crate::warp::rotate_ccw_expand;

const ANGLE_DEG: f64 = -7.5;

pub struct Filmstrip {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    grounds: Vec<RgbaImage>,
    frame_w: u32,
    pitch: i64,
    pad_y: i64,
    frames: Vec<RgbaImage>,
    belt_w: u32,
    belt_h: u32,
    overlay: RgbaImage,
    num_layers: Vec<RgbaImage>,
}

impl Filmstrip {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let accent = ctx.accent_rgb();
        let wf = f64::from(w);
        let hf = f64::from(h);

        let grounds: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_saturation(&ctx.backdrop(i, 0.48), 1.45))
            .collect();

        let strip_h = (hf * 0.66).round() as u32;
        let frame_h = (f64::from(strip_h) * 0.72).round().max(1.0) as u32;
        let frame_w = (f64::from(frame_h) * 1.62).round().max(1.0) as u32;
        let gap = (26.0 * s).round().max(6.0) as i64;
        let pitch = i64::from(frame_w) + gap;
        let pad_y = (i64::from(strip_h) - i64::from(frame_h)) / 2;

        let f_rad = (12.0 * s).round().max(2.0) as f32;
        let f_mask = rounded_mask(frame_w, frame_h, f_rad);
        let f_border = border_layer(
            frame_w,
            frame_h,
            f_rad,
            [255, 255, 255, 58],
            (1.6 * s).round().max(1.0) as f32,
        );
        let mut frames = Vec::with_capacity(count);
        for i in 0..count {
            let mut im = adjust_contrast(&ctx.fit(i, (frame_w, frame_h), 0.5, true), 1.07);
            alpha_composite(&mut im, &f_border);
            put_alpha(&mut im, &f_mask);
            frames.push(im);
        }

        let belt_w = (wf * 1.56).round() as u32;
        let belt_h = strip_h;

        let mut scrim_alpha = vec![0.0f32; (w * h) as usize];
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h as usize {
            let yn = y as f64 / hm1;
            let bot = smooth((yn - 0.54) / 0.46) * 0.94;
            let l_y = smooth((yn - 0.42) / 0.58);
            for x in 0..w as usize {
                let xn = x as f64 / wm1;
                let left = smooth((0.50 - xn) / 0.50) * 0.48 * l_y;
                scrim_alpha[y * w as usize + x] =
                    ((1.0 - (1.0 - bot) * (1.0 - left)) * strength).clamp(0.0, 1.0) as f32;
            }
        }
        let mut overlay = rgba_from_alpha([7, 8, 12], &scrim_alpha, w, h);

        let tshadow = ctx.text_shadow(175);
        let (block, margin, ink_h) = ctx.title_block(
            wf * 0.64,
            Some("text"),
            false,
            GHOST_WHITE,
            Some(SILVER),
            Some(tshadow),
            1.0,
            TextAlign::Left,
        );
        let tx = wf * 0.048;
        let ty = hf * 0.93 - ink_h + ctx.title_offset_y();
        let bar_w = (8.0 * s).round().max(3.0);
        let mut bar_c = Canvas2d::new(w, h);
        bar_c.fill_rounded_rect(
            tx as f32,
            (ty + 6.0 * s) as f32,
            bar_w as f32,
            (ink_h - 10.0 * s).max(2.0) as f32,
            (bar_w * 0.5) as f32,
            [true; 4],
            [accent[0], accent[1], accent[2], 250],
        );
        alpha_composite(&mut overlay, &bar_c.into_rgba());
        composite_at(
            &mut overlay,
            &block,
            tx + bar_w + 22.0 * s - margin,
            ty - margin,
        );

        let num_sz = (36.0 * s).round().max(10.0) as f32;
        let mut num_layers = Vec::with_capacity(count);
        for idx in 0..count {
            let mut nl = rgba_new(w, h);
            let txt = format!("{:02} / {count:02}", idx + 1);
            let tw = tracked_width(ctx.sub_font(), num_sz, &txt, 0.0);
            draw_text_rgba(
                &mut nl,
                ctx.sub_font(),
                num_sz,
                &txt,
                (wf - wf * 0.048) as f32 - tw,
                (hf * 0.90) as f32,
                0.0,
                [SILVER[0], SILVER[1], SILVER[2], 195],
            );
            num_layers.push(nl);
        }

        let _ = (rounded_rect_mask,);
        Self {
            w,
            h,
            s,
            count,
            grounds,
            frame_w,
            pitch,
            pad_y,
            frames,
            belt_w,
            belt_h,
            overlay,
            num_layers,
        }
    }

    fn render_belt(&self, current: usize, slide_px: f64) -> RgbaImage {
        let s = self.s;
        let bw = self.belt_w;
        let bh = self.belt_h;
        let mut belt = rgba_filled(bw, bh, [15, 16, 21, 232]);
        let mut lines = Canvas2d::new(bw, bh);
        let lw = (1.8 * s).round().max(1.0) as f32;
        lines.stroke_line(0.0, 1.0, bw as f32, 1.0, [242, 236, 224, 72], lw, false);
        lines.stroke_line(
            0.0,
            bh as f32 - 2.0,
            bw as f32,
            bh as f32 - 2.0,
            [242, 236, 224, 58],
            lw,
            false,
        );

        let center_x = f64::from(bw) * 0.5 - f64::from(self.frame_w) * 0.5 - slide_px;
        let gap = self.pitch - i64::from(self.frame_w);
        for slot in -2isize..4 {
            let fx = (center_x + slot as f64 * self.pitch as f64).round() as i64;
            if fx + i64::from(self.frame_w) < 0 || fx > i64::from(bw) {
                continue;
            }
            let idx = (current as isize + slot).rem_euclid(self.count as isize) as usize;
            composite_at(&mut belt, &self.frames[idx], fx as f64, self.pad_y as f64);
            let gx = fx - gap / 2;
            if gx > 0 && gx < i64::from(bw) {
                lines.stroke_line(
                    gx as f32,
                    (self.pad_y as f64 + 10.0 * s) as f32,
                    gx as f32,
                    (bh as f64 - self.pad_y as f64 - 10.0 * s) as f32,
                    [255, 255, 255, 26],
                    (1.2 * s).round().max(1.0) as f32,
                    false,
                );
            }
        }

        let hole_w = (34.0 * s).round().max(4.0) as i64;
        let hole_h = (22.0 * s).round().max(3.0) as i64;
        let hole_step = (64.0 * s).round().max(10.0) as i64;
        let hole_r = (5.0 * s).round().max(1.0) as f32;
        let y_top = ((self.pad_y - hole_h) / 2).max(3);
        let y_bot = i64::from(bh) - self.pad_y + (self.pad_y - hole_h) / 2;
        let start = -(slide_px.round() as i64).rem_euclid(hole_step) - hole_step;

        let mut punch = Canvas2d::new(bw, bh);
        let mut hx = start;
        while hx < i64::from(bw) + hole_step {
            lines.stroke_rounded_rect(
                (hx - 1) as f32,
                (y_top - 1) as f32,
                (hole_w + 2) as f32,
                (hole_h + 2) as f32,
                hole_r + 1.0,
                [true; 4],
                [255, 255, 255, 58],
                1.0,
            );
            lines.stroke_rounded_rect(
                (hx - 1) as f32,
                (y_bot - 1) as f32,
                (hole_w + 2) as f32,
                (hole_h + 2) as f32,
                hole_r + 1.0,
                [true; 4],
                [255, 255, 255, 58],
                1.0,
            );
            punch.fill_rounded_rect(
                hx as f32,
                y_top as f32,
                hole_w as f32,
                hole_h as f32,
                hole_r,
                [true; 4],
                [255, 255, 255, 255],
            );
            punch.fill_rounded_rect(
                hx as f32,
                y_bot as f32,
                hole_w as f32,
                hole_h as f32,
                hole_r,
                [true; 4],
                [255, 255, 255, 255],
            );
            hx += hole_step;
        }
        alpha_composite(&mut belt, &lines.into_rgba());
        let final_mask = subtract_luma(&get_alpha(&belt), &punch.into_alpha());
        put_alpha(&mut belt, &final_mask);
        belt
    }
}

impl Cover for Filmstrip {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, self.count, 0.40, |v| v);
        let mut canvas = if progress <= 0.0 {
            self.grounds[current].clone()
        } else {
            blend_rgba(
                &self.grounds[current],
                &self.grounds[following],
                ease_in_out(progress),
            )
        };

        let mut belt = if progress <= 0.0 || self.count <= 1 {
            self.render_belt(current, 0.0)
        } else {
            let move_t = ease_in_out(progress) + (progress * PI).sin() * 0.015 * (1.0 - progress);
            let slide_px = move_t * self.pitch as f64;
            let vel = (ease_in_out((progress + 0.03).min(1.0)) - ease_in_out(progress)).abs()
                * self.pitch as f64;
            let b = self.render_belt(current, slide_px);
            if vel * 0.22 >= 2.0 {
                streak(&b, (vel * 0.22).min(14.0 * self.s), 0.0, 4)
            } else {
                b
            }
        };

        let rotated = rotate_ccw_expand(&belt, -ANGLE_DEG);
        let _ = &mut belt;
        let rx = (f64::from(self.w) - f64::from(rotated.width())) * 0.5;
        let ry =
            (f64::from(self.h) - f64::from(rotated.height())) * 0.5 - f64::from(self.h) * 0.085;
        drop_shadow(
            &mut canvas,
            &rotated,
            rx,
            ry,
            (28.0 * self.s) as f32,
            0.54,
            0.0,
            18.0 * self.s,
        );
        composite_at(&mut canvas, &rotated, rx, ry);

        if progress > 0.0
            && self.count > 1
            && let Some(leak) = sweep((self.w, self.h), progress * 0.7, 0.2, 0.14, 1.0, 0.22)
        {
            alpha_composite(&mut canvas, &leak);
        }
        alpha_composite(&mut canvas, &self.overlay);
        let num_idx = if progress >= 0.5 { following } else { current };
        alpha_composite(&mut canvas, &self.num_layers[num_idx]);
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, _following, progress) = beats(phase, self.count, 0.40, |v| v);
        if progress <= 0.0 || self.count <= 1 {
            Some(0x0F00_0000 | current as u64)
        } else {
            None
        }
    }
}
