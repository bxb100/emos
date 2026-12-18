//! Style 8: `扇面` (Fan) — circular arc fan of posters with spring overshoot (`ease_back`).

use std::collections::HashMap;
use std::sync::Mutex;

use image::RgbaImage;

use crate::canvas::border_layer;
use crate::canvas::rounded_mask;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::filter::gaussian_blur_luma;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::get_alpha;
use crate::gfx::put_alpha;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::scale_luma;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::beats;
use crate::styles::breathe;
use crate::styles::ease_back;
use crate::text::layout::TextAlign;
use crate::warp::Resample;
use crate::warp::resize_rgba;
use crate::warp::rotate_ccw_expand;
use crate::warp::slid;

const STEP_DEG: f64 = 17.0;

pub struct Fan {
    s: f64,
    count: usize,
    grounds: Vec<RgbaImage>,
    shade: RgbaImage,
    orbit: f64,
    pivot: (f64, f64),
    posters: Vec<RgbaImage>,
    overlay: RgbaImage,
    cache: Mutex<HashMap<(usize, i64), RgbaImage>>,
}

impl Fan {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let accent = ctx.accent_rgb();

        let grounds: Vec<RgbaImage> = (0..count).map(|i| ctx.backdrop(i, 0.3)).collect();

        let mut shade_alpha = vec![0.0f32; (w * h) as usize];
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for y in 0..h {
            let yn = f64::from(y) / hm1;
            let a = ((0.86 - yn * 0.5) * strength).clamp(0.0, 1.0) as f32;
            let row = (y as usize) * (w as usize);
            shade_alpha[row..row + w as usize].fill(a);
        }
        let shade = rgba_from_alpha(ctx.base_color(), &shade_alpha, w, h);

        let poster_h = (f64::from(h) * 0.65) as u32;
        let poster_w = (f64::from(poster_h) * 0.68) as u32;
        let orbit = f64::from(h) * 1.42;
        let pivot = (f64::from(w) * 0.5, f64::from(h) * 0.65 + orbit);
        let scale = 2u32;
        let size = ((poster_w * scale).max(2), (poster_h * scale).max(2));
        let radius = (30.0 * s * f64::from(scale)) as f32;
        let mask = rounded_mask(size.0, size.1, radius);
        let border = border_layer(
            size.0,
            size.1,
            radius,
            [255, 255, 255, 60],
            (3.0 * s * f64::from(scale)) as f32,
        );

        let mut posters = Vec::with_capacity(count);
        for index in 0..count {
            let mut poster = adjust_contrast(&ctx.fit(index, size, 0.5, false), 1.05);
            alpha_composite(&mut poster, &border);
            put_alpha(&mut poster, &mask);
            posters.push(poster);
        }

        let tshadow = ctx.text_shadow(150);
        let (block, margin, _ink_h) = ctx.title_block(
            f64::from(w) * 0.8,
            Some("text"),
            false,
            GHOST_WHITE,
            Some(accent),
            Some(tshadow),
            1.0,
            TextAlign::Center,
        );
        let mut overlay = rgba_new(w, h);
        composite_at(
            &mut overlay,
            &block,
            f64::from(w) * 0.1 - margin,
            f64::from(h) * 0.05 - margin + ctx.title_offset_y(),
        );

        Self {
            s,
            count,
            grounds,
            shade,
            orbit,
            pivot,
            posters,
            overlay,
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn draw_poster(&self, canvas: &mut RgbaImage, poster: &RgbaImage, position: f64) {
        let angle = position * STEP_DEG.to_radians();
        let center_x = self.pivot.0 + angle.sin() * self.orbit;
        let center_y = self.pivot.1 - angle.cos() * self.orbit;
        let distance = position.abs();
        let shade = 1.0 - (distance * 0.2).min(0.52);
        let layer = if shade < 1.0 {
            adjust_brightness(poster, shade)
        } else {
            poster.clone()
        };
        let turned = rotate_ccw_expand(&layer, -angle.to_degrees());
        let final_img = resize_rgba(
            &turned,
            (turned.width() / 2).max(1),
            (turned.height() / 2).max(1),
            Resample::Box,
        );
        let x_pos = center_x - f64::from(final_img.width()) * 0.5;
        let y_pos = center_y - f64::from(final_img.height()) * 0.5;

        let alpha = get_alpha(&final_img);
        let glow = gaussian_blur_luma(&alpha, (14.0 * self.s).max(1.0) as f32);
        let scaled = scale_luma(&glow, 0.5);
        let mut shadow = rgba_new(final_img.width(), final_img.height());
        put_alpha(&mut shadow, &scaled);
        composite_at(canvas, &shadow, x_pos, y_pos + 8.0 * self.s);
        composite_at(canvas, &final_img, x_pos, y_pos);
    }
}

impl Cover for Fan {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, following, progress) = beats(phase, self.count, 0.62, |v| ease_back(v, 1.1));
        let key = (current, (progress * 10_000.0).round() as i64);
        if let Ok(guard) = self.cache.lock()
            && let Some(hit) = guard.get(&key)
        {
            return hit.clone();
        }

        let blend = progress.clamp(0.0, 1.0);
        let ground = if blend <= 0.0 {
            self.grounds[current].clone()
        } else {
            blend_rgba(&self.grounds[current], &self.grounds[following], blend)
        };
        let mut canvas = slid(&ground, breathe(phase, 2.0, 0.026), 0.0, 0.0);
        alpha_composite(&mut canvas, &self.shade);

        let mut slots: Vec<isize> = (-4..6).collect();
        slots.sort_by(|&a, &b| {
            (b as f64 - progress)
                .abs()
                .total_cmp(&(a as f64 - progress).abs())
        });
        for slot in slots {
            let position = slot as f64 - progress;
            if position.abs() > 4.6 {
                continue;
            }
            let idx = (current as isize + slot).rem_euclid(self.count as isize) as usize;
            self.draw_poster(&mut canvas, &self.posters[idx], position);
        }
        alpha_composite(&mut canvas, &self.overlay);

        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(key, canvas.clone());
        }
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, _following, progress) = beats(phase, self.count, 0.62, |v| ease_back(v, 1.1));
        if progress == 0.0 {
            Some(0x0800_0000 | current as u64)
        } else {
            None
        }
    }
}
