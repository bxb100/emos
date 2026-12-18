//! Style 1: `序幕` (Gallery) — expanding vertical strips with rising title.

use image::RgbaImage;

use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_bbox;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::with_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::beats;
use crate::styles::ease_in_out;
use crate::styles::smooth;
use crate::styles::sweep;
use crate::text::layout::TextAlign;

const STRIPS: usize = 6;
const START: usize = 2;

pub struct Gallery {
    w: u32,
    h: u32,
    s: f64,
    active_w: u32,
    rest_w: f64,
    bright: Vec<RgbaImage>,
    dim: Vec<RgbaImage>,
    focus: Vec<f64>,
    overlay: RgbaImage,
    block: RgbaImage,
    margin: f64,
    block_y: i32,
    pad: i32,
    block_right: u32,
}

impl Gallery {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let active_w = ((f64::from(w) * 0.34) as u32).max(1);
        let rest_w = (f64::from(w) - f64::from(active_w)) / (STRIPS - 1) as f64;

        let mut bright = Vec::with_capacity(STRIPS);
        let mut dim = Vec::with_capacity(STRIPS);
        let mut focus = Vec::with_capacity(STRIPS);
        for index in 0..STRIPS {
            let (img, fx, _) = ctx.framed(index, (active_w, h), 0.5, true);
            let b = adjust_contrast(&img, 1.04);
            let d = adjust_brightness(&b, 0.84);
            bright.push(b);
            dim.push(d);
            focus.push(fx * f64::from(active_w));
        }

        let mut alpha = vec![0.0f32; (w * h) as usize];
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h {
            let yn = f64::from(y) / hm1;
            let a = (smooth((yn - 0.4) / 0.6) * 0.98 * strength).clamp(0.0, 1.0) as f32;
            let row = (y as usize) * (w as usize);
            alpha[row..row + w as usize].fill(a);
        }
        let overlay = rgba_from_alpha([4, 4, 6], &alpha, w, h);

        let shadow = ctx.text_shadow(110);
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.62,
            Some("tag"),
            true,
            crate::styles::GHOST_WHITE,
            None,
            Some(shadow),
            1.0,
            TextAlign::Left,
        );
        let block_y = (f64::from(h) * 0.925 - ink_h - margin + ctx.title_offset_y()) as i32;
        let pad = (f64::from(w) * 0.024) as i32;
        let block_right = alpha_bbox(&block).map_or(1, |b| b.2);

        Self {
            w,
            h,
            s,
            active_w,
            rest_w,
            bright,
            dim,
            focus,
            overlay,
            block,
            margin,
            block_y,
            pad,
            block_right,
        }
    }

    fn block_x(&self, strip: usize) -> f64 {
        let limit = f64::from(self.w) - f64::from(self.block_right) - f64::from(self.w) * 0.024;
        let panel_left = strip as f64 * self.rest_w;
        (panel_left + f64::from(self.pad) - self.margin).min(limit)
    }
}

impl Cover for Gallery {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, STRIPS, 0.56, ease_in_out);
        let active = (START + current) % STRIPS;
        let upcoming = (START + following) % STRIPS;
        let mut canvas = rgba_new(self.w, self.h);

        let mut cursor = 0.0f64;
        for index in 0..STRIPS {
            let amount = if index == active { 1.0 - progress } else { 0.0 }
                + if index == upcoming { progress } else { 0.0 };
            let width = self.rest_w + (f64::from(self.active_w) - self.rest_w) * amount;
            let x0 = cursor.round() as i64;
            let x1 = (cursor + width).round() as i64;
            cursor += width;
            let shown = (x1 - x0).max(1) as u32;
            let left = (self.focus[index] - f64::from(shown) * 0.5)
                .clamp(0.0, f64::from(self.active_w.saturating_sub(shown)))
                .round() as u32;
            let right = (left + shown).min(self.active_w);
            let strip = if amount <= 0.0 {
                crop_rgba(&self.dim[index], left, 0, right, self.h)
            } else if amount >= 1.0 {
                crop_rgba(&self.bright[index], left, 0, right, self.h)
            } else {
                blend_rgba(
                    &crop_rgba(&self.dim[index], left, 0, right, self.h),
                    &crop_rgba(&self.bright[index], left, 0, right, self.h),
                    amount,
                )
            };
            composite_at(&mut canvas, &strip, x0 as f64, 0.0);
        }

        if let Some(sheen) = sweep((self.w, self.h), phase, 0.2, 0.16, 7.0, 0.35) {
            alpha_composite(&mut canvas, &sheen);
        }
        alpha_composite(&mut canvas, &self.overlay);

        if progress < 0.42 {
            let amount = 1.0 - progress / 0.42;
            composite_at(
                &mut canvas,
                &with_alpha(&self.block, amount),
                self.block_x(active),
                f64::from(self.block_y),
            );
        } else if progress > 0.58 {
            let amount = (progress - 0.58) / 0.42;
            let rise = (1.0 - amount) * 34.0 * self.s;
            composite_at(
                &mut canvas,
                &with_alpha(&self.block, amount),
                self.block_x(upcoming),
                f64::from(self.block_y) + rise,
            );
        }
        canvas
    }
}
