//! Style 7: `详情` (Detail) — hero card with play chip and bottom thumbnail strip morphing up.

use image::GrayImage;
use image::RgbaImage;

use crate::canvas::play_badge;
use crate::canvas::play_chip;
use crate::canvas::rounded_mask;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::paste_luma;
use crate::gfx::paste_masked;
use crate::gfx::rgba_from_alpha;
use crate::gfx::shadow_layer;
use crate::gfx::with_alpha;
use crate::styles::CARD;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::beats;
use crate::styles::breathe;
use crate::styles::ease_in_out;
use crate::styles::ease_out;
use crate::styles::glass_sheen;
use crate::styles::smooth;
use crate::text::layout::TextAlign;
use crate::warp::Resample;
use crate::warp::fit_rgba;
use crate::warp::slid;

pub struct Detail {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    grounds: Vec<RgbaImage>,
    shade: RgbaImage,
    hero_box: (i64, i64),
    hero_size: (u32, u32),
    hero_mask: GrayImage,
    heroes: Vec<RgbaImage>,
    hero_sheen_mask: GrayImage,
    overlay: RgbaImage,
    badge: RgbaImage,
    badge_at: (f64, f64),
    thumb_gap: i64,
    thumb_size: (u32, u32),
    thumb_y: i64,
    thumb_x: i64,
    thumb_mask: GrayImage,
    thumbs: Vec<RgbaImage>,
}

impl Detail {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let grounds: Vec<RgbaImage> = (0..count).map(|i| ctx.backdrop(i, 0.32)).collect();

        let mut shade_alpha = vec![0.0f32; (w * h) as usize];
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h {
            let yn = f64::from(y) / hm1;
            let a = ((0.62 + smooth((yn - 0.45) / 0.45) * 0.36) * strength).clamp(0.0, 1.0) as f32;
            let row = (y as usize) * (w as usize);
            shade_alpha[row..row + w as usize].fill(a);
        }
        let shade = rgba_from_alpha(ctx.base_color(), &shade_alpha, w, h);

        let hero_box = ((f64::from(w) * 0.046) as i64, (f64::from(h) * 0.085) as i64);
        let hero_size = (
            ((f64::from(w) * 0.5) as u32).max(1),
            ((f64::from(h) * 0.585) as u32).max(1),
        );
        let radius = (36.0 * s) as f32;
        let hero_mask = rounded_mask(hero_size.0, hero_size.1, radius);
        let heroes: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_contrast(&ctx.fit(i, hero_size, 0.5, false), 1.05))
            .collect();

        let mut hero_sheen_mask = GrayImage::new(w, h);
        paste_luma(&mut hero_sheen_mask, &hero_mask, hero_box.0, hero_box.1);

        let hero_full = (
            hero_box.0 as i32,
            hero_box.1 as i32,
            (hero_box.0 + i64::from(hero_size.0)) as i32,
            (hero_box.1 + i64::from(hero_size.1)) as i32,
        );
        let mut overlay = shadow_layer(
            (w, h),
            hero_full,
            radius,
            (30.0 * s) as f32,
            0.55,
            (12.0 * s) as i32,
        );

        let badge = play_badge(
            ((f64::from(hero_size.1) * 0.17) as u32).max(4),
            [255, 255, 255, 235],
            [0, 0, 0, 90],
        );
        let inset = (f64::from(hero_size.1) * 0.05) as i64;
        let badge_at = (
            (hero_box.0 + i64::from(hero_size.0) - i64::from(badge.width()) - inset) as f64,
            (hero_box.1 + i64::from(hero_size.1) - i64::from(badge.height()) - inset) as f64,
        );

        let text_x = f64::from(w) * 0.588;
        let tshadow = ctx.text_shadow(120);
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.37,
            Some("text"),
            false,
            GHOST_WHITE,
            None,
            Some(tshadow),
            1.0,
            TextAlign::Left,
        );
        let chip = play_chip(
            ((ctx.sub_size_px() * 1.72) as u32).max(4),
            Some(((ctx.sub_size_px() * 3.0) as u32).max(4)),
            GHOST_WHITE,
            CARD,
        );
        let total = ink_h + 44.0 * s + f64::from(chip.height());
        let top =
            hero_full.1 as f64 + (f64::from(hero_size.1) - total) * 0.5 + ctx.title_offset_y();
        composite_at(&mut overlay, &block, text_x - margin, top - margin);
        composite_at(&mut overlay, &chip, text_x, top + ink_h + 44.0 * s);

        let thumb_gap = (f64::from(w) * 0.0125) as i64;
        let thumb_w =
            ((f64::from(w) - hero_box.0 as f64 * 2.0 - thumb_gap as f64 * 3.0) / 4.0) as u32;
        let thumb_size = (thumb_w.max(1), ((f64::from(h) * 0.235) as u32).max(1));
        let thumb_y = (f64::from(h) * 0.715) as i64;
        let thumb_x = hero_box.0;
        let thumb_mask = rounded_mask(thumb_size.0, thumb_size.1, (26.0 * s) as f32);
        let thumbs: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_brightness(&ctx.fit(i, thumb_size, 0.5, false), 0.86))
            .collect();

        Self {
            w,
            h,
            s,
            count,
            grounds,
            shade,
            hero_box,
            hero_size,
            hero_mask,
            heroes,
            hero_sheen_mask,
            overlay,
            badge,
            badge_at,
            thumb_gap,
            thumb_size,
            thumb_y,
            thumb_x,
            thumb_mask,
            thumbs,
        }
    }
}

impl Cover for Detail {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, self.count, 0.56, ease_in_out);
        let ground = if progress <= 0.0 {
            self.grounds[current].clone()
        } else {
            blend_rgba(&self.grounds[current], &self.grounds[following], progress)
        };
        let mut canvas = slid(&ground, breathe(phase, 2.0, 0.03), 0.0, 0.0);
        alpha_composite(&mut canvas, &self.shade);
        alpha_composite(&mut canvas, &self.overlay);

        let hero = if progress > 0.0 {
            adjust_brightness(&self.heroes[current], 1.0 - 0.45 * progress)
        } else {
            self.heroes[current].clone()
        };
        paste_masked(
            &mut canvas,
            &hero,
            &self.hero_mask,
            self.hero_box.0,
            self.hero_box.1,
        );

        if let Some(sheen) = glass_sheen(
            (self.w, self.h),
            &self.hero_sheen_mask,
            phase,
            11.0,
            0.5,
            0.09,
        ) {
            alpha_composite(&mut canvas, &sheen);
        }
        if progress <= 0.0 {
            composite_at(&mut canvas, &self.badge, self.badge_at.0, self.badge_at.1);
        }

        let step = (i64::from(self.thumb_size.0) + self.thumb_gap) as f64;
        let slots = if progress > 0.0 { 1..5 } else { 0..4 };
        for slot in slots {
            let x_pos = (self.thumb_x as f64 + (slot as f64 - progress) * step).round() as i64;
            let idx = (current + 1 + slot) % self.count;
            paste_masked(
                &mut canvas,
                &self.thumbs[idx],
                &self.thumb_mask,
                x_pos,
                self.thumb_y,
            );
        }
        if progress <= 0.0 {
            return canvas;
        }

        let grow = ease_out(progress);
        let width = (f64::from(self.thumb_size.0)
            + (f64::from(self.hero_size.0) - f64::from(self.thumb_size.0)) * grow)
            as u32;
        let height = (f64::from(self.thumb_size.1)
            + (f64::from(self.hero_size.1) - f64::from(self.thumb_size.1)) * grow)
            as u32;
        let x_pos = (self.thumb_x as f64 + (self.hero_box.0 - self.thumb_x) as f64 * grow) as i64;
        let y_pos = (self.thumb_y as f64 + (self.hero_box.1 - self.thumb_y) as f64 * grow) as i64;
        let flying = fit_rgba(
            &self.heroes[following],
            width.max(1),
            height.max(1),
            Resample::Bilinear,
        );
        let radius = (30.0 * self.s + 6.0 * self.s * grow) as f32;
        let sh = shadow_layer(
            (self.w, self.h),
            (
                x_pos as i32,
                y_pos as i32,
                x_pos as i32 + width as i32,
                y_pos as i32 + height as i32,
            ),
            radius,
            (26.0 * self.s) as f32,
            0.55,
            (10.0 * self.s) as i32,
        );
        alpha_composite(&mut canvas, &sh);
        let flying_mask = rounded_mask(width.max(1), height.max(1), radius);
        paste_masked(&mut canvas, &flying, &flying_mask, x_pos, y_pos);
        if progress > 0.8 {
            let b = with_alpha(&self.badge, (progress - 0.8) / 0.2);
            composite_at(&mut canvas, &b, self.badge_at.0, self.badge_at.1);
        }
        canvas
    }
}
