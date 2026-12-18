//! Style 2: `巨幕` (Titan) — full-bleed hero cross-zoom with rounded PiP preview card.

use image::GrayImage;
use image::RgbaImage;

use crate::canvas::border_layer;
use crate::canvas::play_badge;
use crate::canvas::rounded_mask;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::paste_masked;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::shadow_layer;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::beats;
use crate::styles::breathe;
use crate::styles::ease_in_out;
use crate::styles::smooth;
use crate::styles::sweep;
use crate::text::layout::TextAlign;
use crate::warp::slid;

pub struct Titan {
    w: u32,
    h: u32,
    count: usize,
    frames: Vec<RgbaImage>,
    overlay: RgbaImage,
    card_box: (i64, i64),
    card_size: (u32, u32),
    card_mask: GrayImage,
    cards: Vec<RgbaImage>,
}

impl Titan {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;

        let frames: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_contrast(&ctx.fit(i, (w, h), 0.57, false), 1.05))
            .collect();

        let mut alpha = vec![0.0f32; (w * h) as usize];
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h {
            let yn = f64::from(y) / hm1;
            let bottom = smooth((yn - 0.38) / 0.62) * 0.92;
            let row = (y as usize) * (w as usize);
            for x in 0..w {
                let xn = f64::from(x) / wm1;
                let side = smooth((0.62 - xn) / 0.62) * 0.72;
                let a = (1.0 - (1.0 - side) * (1.0 - bottom)) * strength;
                alpha[row + x as usize] = a.clamp(0.0, 1.0) as f32;
            }
        }
        let mut overlay = rgba_from_alpha([6, 6, 8], &alpha, w, h);

        let card_w = ((f64::from(w) * 0.2) as u32).max(1);
        let card_h = ((f64::from(h) * 0.235) as u32).max(1);
        let card_box = (
            i64::from(w) - (f64::from(w) * 0.036) as i64 - i64::from(card_w),
            i64::from(h) - (f64::from(h) * 0.075) as i64 - i64::from(card_h),
        );
        let radius = (32.0 * s) as f32;
        let card_size = (card_w, card_h);
        let card_mask = rounded_mask(card_w, card_h, radius);

        let badge = play_badge(
            ((f64::from(card_h) * 0.3) as u32).max(4),
            [255, 255, 255, 235],
            [255, 255, 255, 42],
        );
        let inset = (f64::from(card_h) * 0.07) as i64;
        let border = border_layer(
            card_w,
            card_h,
            radius,
            [255, 255, 255, 80],
            (2.0 * s) as f32,
        );

        let mut cards = Vec::with_capacity(count);
        for index in 0..count {
            let mut card = adjust_brightness(&ctx.fit(index, card_size, 0.5, false), 0.86);
            composite_at(
                &mut card,
                &badge,
                (i64::from(card_w) - i64::from(badge.width()) - inset) as f64,
                (i64::from(card_h) - i64::from(badge.height()) - inset) as f64,
            );
            alpha_composite(&mut card, &border);
            cards.push(card);
        }

        let sh_box = (
            card_box.0 as i32,
            card_box.1 as i32,
            (card_box.0 + i64::from(card_w)) as i32,
            (card_box.1 + i64::from(card_h)) as i32,
        );
        let shadow = shadow_layer(
            (w, h),
            sh_box,
            radius,
            (26.0 * s) as f32,
            0.55,
            (10.0 * s) as i32,
        );
        alpha_composite(&mut overlay, &shadow);

        let tshadow = ctx.text_shadow(150);
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.68,
            Some("tag"),
            true,
            GHOST_WHITE,
            None,
            Some(tshadow),
            1.0,
            TextAlign::Left,
        );
        composite_at(
            &mut overlay,
            &block,
            f64::from(w) * 0.046 - margin,
            f64::from(h) * 0.915 - ink_h - margin + ctx.title_offset_y(),
        );

        Self {
            w,
            h,
            count,
            frames,
            overlay,
            card_box,
            card_size,
            card_mask,
            cards,
        }
    }
}

impl Cover for Titan {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, self.count, 0.54, ease_in_out);
        let mut image = if progress > 0.0 {
            blend_rgba(
                &slid(&self.frames[current], 1.0 + 0.09 * progress, 0.0, 0.0),
                &slid(&self.frames[following], 1.09 - 0.09 * progress, 0.0, 0.0),
                progress,
            )
        } else {
            self.frames[current].clone()
        };

        let zoom_b = breathe(phase, 2.0, 0.035);
        let mut canvas = crate::warp::slid(&image, zoom_b, 0.0, 0.0);
        let _ = &mut image;
        if let Some(sheen) = sweep((self.w, self.h), phase, 0.55, 0.14, 7.0, 0.35) {
            alpha_composite(&mut canvas, &sheen);
        }
        alpha_composite(&mut canvas, &self.overlay);

        let card_now = &self.cards[following];
        let card_next = &self.cards[(following + 1) % self.count];
        let card = if progress <= 0.0 {
            card_now.clone()
        } else {
            let shift = (f64::from(self.card_size.1) * progress).round();
            let mut c = rgba_new(self.card_size.0, self.card_size.1);
            composite_at(&mut c, card_now, 0.0, -shift);
            composite_at(&mut c, card_next, 0.0, f64::from(self.card_size.1) - shift);
            c
        };
        paste_masked(
            &mut canvas,
            &card,
            &self.card_mask,
            self.card_box.0,
            self.card_box.1,
        );
        canvas
    }
}
