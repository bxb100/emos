//! Style 6: `景深` (Depth) — receding card stack with foreground Z-order fly-away.

use image::GrayImage;
use image::RgbaImage;

use crate::canvas::border_layer;
use crate::canvas::rounded_mask;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::multiply_alpha;
use crate::gfx::paste_luma;
use crate::gfx::put_alpha;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::shadow_layer;
use crate::gfx::with_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::beats;
use crate::styles::ease_in_out;
use crate::styles::glass_sheen;
use crate::styles::smooth;
use crate::text::layout::TextAlign;
use crate::warp::Resample;
use crate::warp::resize_rgba;

const LEVELS: usize = 3;

pub struct Depth {
    w: u32,
    h: u32,
    count: usize,
    grounds: Vec<RgbaImage>,
    front_size: (u32, u32),
    center: (f64, f64),
    front_mask: GrayImage,
    cards: Vec<RgbaImage>,
    overlay: RgbaImage,
    front_shadow: RgbaImage,
}

impl Depth {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let grounds: Vec<RgbaImage> = (0..count).map(|i| ctx.backdrop(i, 0.34)).collect();

        let front_size = (
            ((f64::from(w) * 0.7) as u32).max(1),
            ((f64::from(h) * 0.72) as u32).max(1),
        );
        let center = (f64::from(w) * 0.5, f64::from(h) * 0.595);
        let radius = (38.0 * s) as f32;
        let mask = rounded_mask(front_size.0, front_size.1, radius);

        let left = (center.0 - f64::from(front_size.0) * 0.5).round() as i32;
        let top = (center.1 - f64::from(front_size.1) * 0.5).round() as i32;

        let mut front_mask = GrayImage::new(w, h);
        paste_luma(&mut front_mask, &mask, i64::from(left), i64::from(top));

        let border = border_layer(
            front_size.0,
            front_size.1,
            radius,
            [255, 255, 255, 44],
            (2.0 * s) as f32,
        );
        let mut cards = Vec::with_capacity(count);
        for index in 0..count {
            let mut card = adjust_contrast(&ctx.fit(index, front_size, 0.5, false), 1.05);
            alpha_composite(&mut card, &border);
            put_alpha(&mut card, &mask);
            cards.push(card);
        }

        let mut overlay = rgba_new(w, h);
        let mut scrim_alpha = vec![0.0f32; (front_size.0 * front_size.1) as usize];
        let hm1 = (front_size.1.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..front_size.1 {
            let yn = f64::from(y) / hm1;
            let a = (smooth((yn - 0.3) / 0.7) * 0.94 * strength).clamp(0.0, 1.0) as f32;
            let row = (y as usize) * (front_size.0 as usize);
            scrim_alpha[row..row + front_size.0 as usize].fill(a);
        }
        let mut scrim = rgba_from_alpha([4, 4, 6], &scrim_alpha, front_size.0, front_size.1);
        multiply_alpha(&mut scrim, &mask);
        composite_at(&mut overlay, &scrim, f64::from(left), f64::from(top));

        let pad = f64::from(front_size.0) * 0.05;
        let tshadow = ctx.text_shadow(130);
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(front_size.0) * 0.86,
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
            f64::from(left) + pad - margin,
            f64::from(top) + f64::from(front_size.1) * 0.92 - ink_h - margin + ctx.title_offset_y(),
        );

        let shadow_box = (
            left,
            top,
            left + front_size.0 as i32,
            top + front_size.1 as i32,
        );
        let front_shadow = shadow_layer(
            (w, h),
            shadow_box,
            radius,
            (30.0 * s) as f32,
            0.6,
            (12.0 * s) as i32,
        );

        Self {
            w,
            h,
            count,
            grounds,
            front_size,
            center,
            front_mask,
            cards,
            overlay,
            front_shadow,
        }
    }

    fn draw_card(&self, canvas: &mut RgbaImage, card: &RgbaImage, level: f64) {
        let (scale, rise, shade, fade) = if level >= 0.0 {
            let fade = if level <= (LEVELS - 1) as f64 {
                1.0
            } else {
                (LEVELS as f64 - level).max(0.0)
            };
            (
                1.0 - 0.105 * level,
                level * f64::from(self.h) * 0.098,
                1.0 - 0.24 * level,
                fade,
            )
        } else {
            (
                1.0 - level * 0.34,
                level * f64::from(self.h) * 0.05,
                1.0,
                (1.0 + level * 1.15).max(0.0),
            )
        };
        if fade <= 0.0 {
            return;
        }
        let sw = ((f64::from(self.front_size.0) * scale) as u32).max(2);
        let sh = ((f64::from(self.front_size.1) * scale) as u32).max(2);
        let mut layer = resize_rgba(card, sw, sh, Resample::Bilinear);
        if shade < 1.0 {
            layer = adjust_brightness(&layer, shade.max(0.2));
        }
        let faded = with_alpha(&layer, fade);
        composite_at(
            canvas,
            &faded,
            self.center.0 - f64::from(sw) * 0.5,
            self.center.1 - rise - f64::from(sh) * 0.5,
        );
    }
}

impl Cover for Depth {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, self.count, 0.62, ease_in_out);
        let mut canvas = if progress <= 0.0 {
            self.grounds[current].clone()
        } else {
            blend_rgba(&self.grounds[current], &self.grounds[following], progress)
        };

        for depth in (2..=LEVELS).rev() {
            self.draw_card(
                &mut canvas,
                &self.cards[(current + depth) % self.count],
                depth as f64 - progress,
            );
        }

        if progress <= 0.0 {
            self.draw_card(&mut canvas, &self.cards[(current + 1) % self.count], 1.0);
            alpha_composite(&mut canvas, &self.front_shadow);
            self.draw_card(&mut canvas, &self.cards[current], 0.0);
            alpha_composite(&mut canvas, &self.overlay);
            if let Some(sheen) =
                glass_sheen((self.w, self.h), &self.front_mask, phase, 10.0, 0.1, 0.1)
            {
                alpha_composite(&mut canvas, &sheen);
            }
            return canvas;
        }

        alpha_composite(&mut canvas, &self.front_shadow);
        self.draw_card(
            &mut canvas,
            &self.cards[(current + 1) % self.count],
            1.0 - progress,
        );
        alpha_composite(&mut canvas, &self.overlay);
        self.draw_card(&mut canvas, &self.cards[current], -progress);
        canvas
    }
}
