//! Style 4: `预告` (Trailer) — skewed parallelogram window with staggered bands and slanted ticks.

use std::collections::HashMap;
use std::sync::Mutex;

use image::GrayImage;
use image::RgbaImage;

use crate::canvas::Canvas2d;
use crate::canvas::play_badge;
use crate::canvas::polygon_mask;
use crate::color::mix;
use crate::filter::adjust_contrast;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::paste_masked;
use crate::gfx::paste_solid_masked;
use crate::gfx::put_alpha;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::scale_luma;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::SILVER;
use crate::styles::ease;
use crate::styles::ease_out;
use crate::styles::glass_sheen;
use crate::styles::smooth;
use crate::text::draw_text_rgba;
use crate::text::layout::TextAlign;
use crate::text::layout::TitlePart;
use crate::text::text_vertical_ink;
use crate::text::tracked_width;
use crate::warp::Resample;
use crate::warp::resize_rgba;

const BANDS: usize = 5;
const TICK_HEIGHT: f64 = 0.085;
const TICK_MIN_HEIGHT: f64 = 15.0;
const TICK_IDLE_ALPHA: f64 = 190.0;

pub struct Trailer {
    w: u32,
    h: u32,
    count: usize,
    accent: [u8; 3],
    window_mask: GrayImage,
    bands: Vec<GrayImage>,
    bar_mask: GrayImage,
    window_at: (i64, i64),
    bar_at: (i64, i64),
    skew_ratio: f64,
    windows: Vec<RgbaImage>,
    bars: Vec<RgbaImage>,
    grounds: Vec<RgbaImage>,
    shade: RgbaImage,
    overlay: RgbaImage,
    tick_height: f64,
    tick_idle_height: f64,
    tick_idle: f64,
    tick_active: f64,
    tick_step: f64,
    tick_pad: f64,
    tick_size: (u32, u32),
    tick_at: (f64, f64),
    tick_baseline: f64,
    tick_cache: Mutex<HashMap<(usize, usize, i64), RgbaImage>>,
    counters: Vec<RgbaImage>,
    counter_at: (f64, f64),
}

impl Trailer {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let count = ctx.count;
        let accent = ctx.accent_rgb();

        let top = (f64::from(h) * 0.075) as i64;
        let bottom = (f64::from(h) * 0.925) as i64;
        let skew = f64::from(w) * 0.098;
        let left = f64::from(w) * 0.492;
        let right = f64::from(w) * 0.872;
        let top_f = top as f32;
        let bottom_f = bottom as f32;
        let skew_f = skew as f32;

        let main_pts = [
            (left as f32, top_f),
            (right as f32, top_f),
            (right as f32 - skew_f, bottom_f),
            (left as f32 - skew_f, bottom_f),
        ];
        let bar_left = right + f64::from(w) * 0.022;
        let bar_right = right + f64::from(w) * 0.06;
        let bar_pts = [
            (bar_left as f32, top_f),
            (bar_right as f32, top_f),
            (bar_right as f32 - skew_f, bottom_f),
            (bar_left as f32 - skew_f, bottom_f),
        ];

        let window_mask = polygon_mask(w, h, &main_pts);
        let skew_ratio = skew / (bottom - top) as f64;
        let mut bands = Vec::with_capacity(BANDS);
        for band in 0..BANDS {
            let first = left + (right - left) * band as f64 / BANDS as f64;
            let second = left + (right - left) * (band + 1) as f64 / BANDS as f64;
            bands.push(polygon_mask(
                w,
                h,
                &[
                    (first as f32, top_f),
                    (second as f32, top_f),
                    (second as f32 - skew_f, bottom_f),
                    (first as f32 - skew_f, bottom_f),
                ],
            ));
        }
        let bar_mask = polygon_mask(w, h, &bar_pts);
        let window_at = ((left - skew) as i64, top);
        let win_size = (
            ((right - left + skew) as u32 + 1).max(1),
            (bottom - top).max(1) as u32,
        );
        let bar_at = ((bar_left - skew) as i64, top);
        let bar_size = (
            ((bar_right - bar_left + skew) as u32 + 1).max(1),
            (bottom - top).max(1) as u32,
        );

        let windows: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_contrast(&ctx.fit(i, win_size, 0.5, true), 1.05))
            .collect();
        let bars: Vec<RgbaImage> = (0..count)
            .map(|i| ctx.fit(i, bar_size, 0.5, true))
            .collect();
        let grounds: Vec<RgbaImage> = (0..count).map(|i| ctx.backdrop(i, 0.36)).collect();

        let mut shade_alpha = vec![0.0f32; (w * h) as usize];
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        for x in 0..w {
            let xn = f64::from(x) / wm1;
            let a = ((smooth((0.62 - xn) / 0.5) * 0.92 + 0.1).clamp(0.0, 1.0) * strength)
                .clamp(0.0, 1.0) as f32;
            for y in 0..h {
                shade_alpha[(y as usize) * (w as usize) + (x as usize)] = a;
            }
        }
        let shade = rgba_from_alpha(ctx.base_color(), &shade_alpha, w, h);

        let mut overlay = rgba_new(w, h);
        let margin_x = f64::from(w) * 0.05;
        let (block, margin, ink_h) = ctx.title_block(
            f64::from(w) * 0.345,
            None,
            false,
            GHOST_WHITE,
            None,
            None,
            1.0,
            TextAlign::Left,
        );

        let mut ribbon_bottom = (f64::from(h) * 0.085) as i64;
        if ctx.has_sub() {
            let sub = ctx.layout(f64::from(w) * 0.33, TitlePart::Sub, 1.0);
            let pad_y = ctx.sub_size_px() * 0.42;
            let rh = (f64::from(sub.height) + pad_y * 2.0) as i64;
            let end = margin_x + f64::from(sub.sub_width) + f64::from(w) * 0.018;
            let slant = rh as f64 * 0.62;
            let ry = ribbon_bottom as f32;
            let rmask = polygon_mask(
                w,
                h,
                &[
                    (0.0, ry),
                    ((end + slant) as f32, ry),
                    (end as f32, (ribbon_bottom + rh) as f32),
                    (0.0, (ribbon_bottom + rh) as f32),
                ],
            );
            paste_solid_masked(
                &mut overlay,
                [accent[0], accent[1], accent[2], 255],
                &rmask,
                0,
                0,
            );
            let sub_img = sub.render(
                (w, h),
                margin_x,
                ribbon_bottom as f64 + pad_y - f64::from(sub.offset_y),
                TextAlign::Left,
                [
                    crate::styles::CARD[0],
                    crate::styles::CARD[1],
                    crate::styles::CARD[2],
                    255,
                ],
                [
                    crate::styles::CARD[0],
                    crate::styles::CARD[1],
                    crate::styles::CARD[2],
                    255,
                ],
                None,
            );
            alpha_composite(&mut overlay, &sub_img);
            ribbon_bottom += rh;
        }

        // Ticks geometry
        let tick_height = (f64::from(h) * TICK_HEIGHT).max(TICK_MIN_HEIGHT);
        let tick_idle_height = tick_height * 0.68;
        let tick_idle = (f64::from(w) * 0.0034).max(2.4);
        let tick_active = (f64::from(w) * 0.0085).max(4.6);
        let span = count.saturating_sub(1).max(1) as f64;
        let tick_step = ((f64::from(w) * 0.16) / span)
            .min(f64::from(w) * 0.032)
            .max(tick_idle * 2.0);
        let tick_pad = (tick_active - tick_idle) * 0.5;
        let ticks_width = tick_step * span + tick_active + tick_height * skew_ratio;
        let strip_size = ((ticks_width + 3.0) as u32, (tick_height + 2.0) as u32);
        let tick_at = (margin_x - tick_pad, bottom as f64 - f64::from(strip_size.1));
        let tick_baseline = f64::from(strip_size.1) - 1.0;
        let ticks_top = bottom as f64 - tick_height;

        // Counters
        let c_left = margin_x + ticks_width + f64::from(w) * 0.016;
        let c_h = (f64::from(h) * 0.05).max(9.5);
        let ss = 3u32;
        let (ink_top, ink_bot) = text_vertical_ink(ctx.sub_font(), 1000.0, "0");
        let digit_span = f64::from(ink_bot - ink_top).max(1.0);
        let large_sz = (c_h * f64::from(ss) / digit_span * 1000.0) as f32;
        let small_sz = large_sz * 0.7;
        let base_bot = text_vertical_ink(ctx.sub_font(), large_sz, "0").1;
        let c_size = ((f64::from(w) * 0.2) as u32, (c_h * 1.4) as u32);
        let counter_at = (c_left.floor(), (bottom as f64 - c_h * 1.2).floor());
        let base_y = (c_h * 1.2 * f64::from(ss)) as f32 - base_bot;
        let mut counters = Vec::with_capacity(count);
        for index in 0..count {
            let mut layer = rgba_new(c_size.0 * ss, c_size.1 * ss);
            let t1 = format!("{:02}", index + 1);
            draw_text_rgba(
                &mut layer,
                ctx.sub_font(),
                large_sz,
                &t1,
                0.0,
                base_y,
                0.0,
                [GHOST_WHITE[0], GHOST_WHITE[1], GHOST_WHITE[2], 255],
            );
            let t1_w = tracked_width(ctx.sub_font(), large_sz, &t1, 0.0);
            let t2 = format!("/ {count:02}");
            draw_text_rgba(
                &mut layer,
                ctx.sub_font(),
                small_sz,
                &t2,
                t1_w + (c_h * f64::from(ss) * 0.32) as f32,
                base_y,
                0.0,
                [SILVER[0], SILVER[1], SILVER[2], 215],
            );
            counters.push(resize_rgba(&layer, c_size.0, c_size.1, Resample::Lanczos));
        }

        let center = (ribbon_bottom as f64 + ticks_top) * 0.5 + ctx.title_offset_y();
        composite_at(
            &mut overlay,
            &block,
            margin_x - margin,
            center - ink_h * 0.5 - margin,
        );

        let badge = play_badge(
            ((f64::from(h) * 0.135) as u32).max(4),
            [255, 255, 255, 235],
            [0, 0, 0, 96],
        );
        let inset = f64::from(h) * 0.035;
        composite_at(
            &mut overlay,
            &badge,
            right - skew - f64::from(badge.width()) - inset,
            bottom as f64 - f64::from(badge.height()) - inset,
        );

        Self {
            w,
            h,
            count,
            accent,
            window_mask,
            bands,
            bar_mask,
            window_at,
            bar_at,
            skew_ratio,
            windows,
            bars,
            grounds,
            shade,
            overlay,
            tick_height,
            tick_idle_height,
            tick_idle,
            tick_active,
            tick_step,
            tick_pad,
            tick_size: strip_size,
            tick_at,
            tick_baseline,
            tick_cache: Mutex::new(HashMap::new()),
            counters,
            counter_at,
        }
    }

    fn tick_strip(&self, current: usize, following: usize, progress: f64) -> RgbaImage {
        let key = (current, following, (progress * 1000.0).round() as i64);
        if let Ok(guard) = self.tick_cache.lock()
            && let Some(hit) = guard.get(&key)
        {
            return hit.clone();
        }

        let ss = 4.0f32;
        let mut canvas = Canvas2d::new(self.tick_size.0 * 4, self.tick_size.1 * 4);
        for index in 0..self.count {
            let amount = if index == current {
                1.0 - progress
            } else {
                0.0
            } + if index == following { progress } else { 0.0 };
            let stroke = self.tick_idle + (self.tick_active - self.tick_idle) * amount;
            let height =
                self.tick_idle_height + (self.tick_height - self.tick_idle_height) * amount;
            let slant = height * self.skew_ratio;
            let x_pos =
                self.tick_pad + index as f64 * self.tick_step + (self.tick_idle - stroke) * 0.5;
            let bottom = self.tick_baseline;
            let top = self.tick_baseline - height;
            let color = mix([255, 255, 255], self.accent, amount);
            let alpha = (TICK_IDLE_ALPHA + (255.0 - TICK_IDLE_ALPHA) * amount).round() as u8;
            canvas.fill_polygon(
                &[
                    ((x_pos + slant) as f32 * ss, top as f32 * ss),
                    ((x_pos + slant + stroke) as f32 * ss, top as f32 * ss),
                    ((x_pos + stroke) as f32 * ss, bottom as f32 * ss),
                    (x_pos as f32 * ss, bottom as f32 * ss),
                ],
                [color[0], color[1], color[2], alpha],
            );
        }
        let mut strip = resize_rgba(
            &canvas.into_rgba(),
            self.tick_size.0,
            self.tick_size.1,
            Resample::Box,
        );
        // Ensure tick strip keeps sharp coverage.
        let _ = (put_alpha, scale_luma, &mut strip);
        if let Ok(mut guard) = self.tick_cache.lock() {
            guard.insert(key, strip.clone());
        }
        strip
    }
}

impl Cover for Trailer {
    fn frame(&self, phase: f64) -> RgbaImage {
        let position = phase.rem_euclid(1.0) * self.count as f64;
        let current = (position.floor() as usize) % self.count;
        let following = (current + 1) % self.count;
        let local = position - position.floor();
        let hold = 0.56;
        let raw = if local > hold {
            (local - hold) / (1.0 - hold)
        } else {
            0.0
        };
        let progress = ease(raw);

        let mut ground = self.grounds[current].clone();
        let mut window = rgba_new(self.w, self.h);
        composite_at(
            &mut window,
            &self.windows[current],
            self.window_at.0 as f64,
            self.window_at.1 as f64,
        );
        let mut bar = self.bars[following].clone();

        if raw > 0.0 {
            ground = blend_rgba(&ground, &self.grounds[following], progress);
            bar = blend_rgba(&bar, &self.bars[(following + 1) % self.count], progress);
            let incoming = &self.windows[following];
            for (band, mask) in self.bands.iter().enumerate() {
                let start = band as f64 * 0.1;
                let amount = ease_out((raw - start) / (1.0 - 0.1 * (BANDS - 1) as f64));
                if amount <= 0.0 {
                    continue;
                }
                let sign = if band % 2 == 1 { 1.0 } else { -1.0 };
                let offset_y = ((1.0 - amount) * f64::from(self.h) * sign).round();
                let offset_x = (-offset_y * self.skew_ratio).round();
                let mut moved = window.clone();
                composite_at(
                    &mut moved,
                    incoming,
                    self.window_at.0 as f64 + offset_x,
                    self.window_at.1 as f64 + offset_y,
                );
                paste_masked(&mut window, &moved, mask, 0, 0);
            }
        }

        let mut canvas = ground;
        alpha_composite(&mut canvas, &self.shade);
        paste_masked(&mut canvas, &window, &self.window_mask, 0, 0);

        let mut bar_layer = rgba_new(self.w, self.h);
        composite_at(
            &mut bar_layer,
            &bar,
            self.bar_at.0 as f64,
            self.bar_at.1 as f64,
        );
        paste_masked(&mut canvas, &bar_layer, &self.bar_mask, 0, 0);

        if let Some(sheen) =
            glass_sheen((self.w, self.h), &self.window_mask, phase, 9.0, 0.72, 0.15)
        {
            alpha_composite(&mut canvas, &sheen);
        }
        alpha_composite(&mut canvas, &self.overlay);

        let strip = self.tick_strip(current, following, progress);
        composite_at(&mut canvas, &strip, self.tick_at.0, self.tick_at.1);
        let counter_idx = if progress >= 0.5 { following } else { current };
        composite_at(
            &mut canvas,
            &self.counters[counter_idx],
            self.counter_at.0,
            self.counter_at.1,
        );
        canvas
    }
}
