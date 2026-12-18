//! Style 5: `环幕` (Surround) — concave cylindrical wrap-around cards with 3D perspective warps.

use std::f64::consts::PI;

use image::RgbaImage;

use crate::canvas::rounded_mask;
use crate::color::mix;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::beats;
use crate::styles::ease_in_out;
use crate::styles::smooth;
use crate::styles::sweep;
use crate::text::layout::TextAlign;
use crate::warp::warp_onto;

pub struct Surround {
    w: u32,
    h: u32,
    count: usize,
    ground: RgbaImage,
    card_size: (u32, u32),
    cards: Vec<RgbaImage>,
    radius: f64,
    focal: f64,
    step: f64,
    overlay: RgbaImage,
}

impl Surround {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let gc = mix([6, 6, 8], ctx.tint, 0.04 * ctx.ratio);
        let ground = rgba_filled(w, h, [gc[0], gc[1], gc[2], 255]);

        let card_size = (
            ((f64::from(w) * 0.415) as u32).max(1),
            ((f64::from(h) * 0.87) as u32).max(1),
        );
        let radius_px = (26.0 * s) as f32;
        let mask = rounded_mask(card_size.0, card_size.1, radius_px);
        let mut cards = Vec::with_capacity(count);
        for index in 0..count {
            let mut card = adjust_contrast(&ctx.fit(index, card_size, 0.5, true), 1.05);
            put_alpha(&mut card, &mask);
            cards.push(card);
        }

        let radius = f64::from(w) * 0.62;
        let focal = f64::from(w) * 0.98;
        let step = (f64::from(card_size.0) + f64::from(w) * 0.022) / radius;

        let mut alpha = vec![0.0f32; (w * h) as usize];
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h {
            let yn = f64::from(y) / hm1;
            let a = (smooth((yn - 0.46) / 0.54) * 0.95 * strength).clamp(0.0, 1.0) as f32;
            let row = (y as usize) * (w as usize);
            alpha[row..row + w as usize].fill(a);
        }
        let mut overlay = rgba_from_alpha([4, 4, 6], &alpha, w, h);
        let tshadow = ctx.text_shadow(150);
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.74,
            Some("tag"),
            false,
            GHOST_WHITE,
            None,
            Some(tshadow),
            1.0,
            TextAlign::Center,
        );
        composite_at(
            &mut overlay,
            &block,
            f64::from(w) * 0.13 - margin,
            f64::from(h) * 0.925 - ink_h - margin + ctx.title_offset_y(),
        );

        Self {
            w,
            h,
            count,
            ground,
            card_size,
            cards,
            radius,
            focal,
            step,
            overlay,
        }
    }

    fn quad(&self, angle: f64) -> [(f64, f64); 4] {
        let half_w = f64::from(self.card_size.0) * 0.5;
        let half_h = f64::from(self.card_size.1) * 0.5;
        let center_x = self.radius * angle.sin();
        let center_z = -self.radius * (1.0 - angle.cos());
        let cos_a = angle.cos();
        let sin_a = angle.sin();

        let local = [
            (-half_w, -half_h),
            (half_w, -half_h),
            (half_w, half_h),
            (-half_w, half_h),
        ];
        let mut corners = [(0.0, 0.0); 4];
        for (i, &(lx, ly)) in local.iter().enumerate() {
            let wx = center_x + lx * cos_a;
            let wz = center_z - lx * sin_a;
            let scale = self.focal / (self.focal + wz).max(self.focal * 0.25);
            corners[i] = (
                f64::from(self.w) * 0.5 + wx * scale,
                f64::from(self.h) * 0.5 + ly * scale,
            );
        }
        corners
    }
}

impl Cover for Surround {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, _following, progress) = beats(phase, self.count, 0.62, ease_in_out);
        let swing = 0.05 * (phase * 2.0 * PI * 3.0).sin();
        let mut canvas = self.ground.clone();

        let mut slots: Vec<(f64, isize, f64)> = Vec::new();
        let max_angle = 84.0f64.to_radians();
        for slot in -2isize..4 {
            let position = slot as f64 - progress + swing;
            let angle = position * self.step;
            if angle.abs() < max_angle {
                slots.push((position.abs(), slot, angle));
            }
        }
        slots.sort_by(|a, b| b.0.total_cmp(&a.0));

        for (distance, slot, angle) in slots {
            let idx = (current as isize + slot).rem_euclid(self.count as isize) as usize;
            let card = &self.cards[idx];
            let shade = 1.0 - (distance * 0.36).min(0.5);
            let shaded = adjust_brightness(card, shade);
            warp_onto(&mut canvas, &shaded, self.quad(angle), 2);
        }
        if let Some(sheen) = sweep((self.w, self.h), phase, 0.35, 0.1, 7.0, 0.35) {
            alpha_composite(&mut canvas, &sheen);
        }
        alpha_composite(&mut canvas, &self.overlay);
        canvas
    }
}
