//! Style 14: `叠影` (LayerCard) — museum 3D card-deck fan with acrylic bevel and arc fly-away.

use std::f64::consts::PI;

use image::GrayImage;
use image::RgbaImage;

use super::lerp;
use crate::canvas::Canvas2d;
use crate::canvas::border_layer;
use crate::canvas::rounded_mask;
use crate::filter::adjust_brightness;
use crate::filter::adjust_contrast;
use crate::filter::autocontrast_luma;
use crate::filter::gaussian_blur_luma;
use crate::filter::gaussian_blur_rgba;
use crate::filter::streak;
use crate::filter::to_grayscale;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::drop_shadow;
use crate::gfx::get_alpha;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::with_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::ease_back;
use crate::styles::ease_in_out;
use crate::styles::glass_sheen;
use crate::styles::poster::Palette;
use crate::styles::poster::apply_grain;
use crate::styles::poster::beat;
use crate::styles::poster::bounded_layout;
use crate::styles::poster::compute_palettes;
use crate::styles::poster::gradient_fill;
use crate::styles::poster::palette_at;
use crate::styles::poster::poster_image;
use crate::styles::poster::settled_hue;
use crate::styles::poster::wall_tooth;
use crate::styles::smooth;
use crate::text::draw_text_rgba;
use crate::text::layout::TextAlign;
use crate::text::layout::TextShadow;
use crate::text::layout::TitlePart;
use crate::text::tracked_width;
use crate::warp::Resample;
use crate::warp::resize_rgba;
use crate::warp::rotate_ccw_expand;

fn directional_bevel_border(
    w: u32,
    h: u32,
    radius: f32,
    border_w: f32,
    top_alpha: f32,
    bot_alpha: f32,
) -> RgbaImage {
    let ring = border_layer(w, h, radius, [255, 255, 255, 255], border_w);
    let ra = get_alpha(&ring);
    let mut out = rgba_new(w, h);
    let wm1 = (w.saturating_sub(1)).max(1) as f32;
    let hm1 = (h.saturating_sub(1)).max(1) as f32;
    for y in 0..h {
        let yf = y as f32 / hm1;
        for x in 0..w {
            let xf = x as f32 / wm1;
            let diag = (1.0 - (xf * 0.52 + yf * 0.48)).clamp(0.0, 1.0);
            let light = (bot_alpha + (top_alpha - bot_alpha) * diag.powf(1.35)) / 255.0;
            let a = (f32::from(ra.get_pixel(x, y).0[0]) * light).clamp(0.0, 255.0) as u8;
            out.put_pixel(x, y, image::Rgba([252, 250, 247, a]));
        }
    }
    out
}

pub struct LayerCard {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    card_cx: f64,
    card_cy: f64,
    poses: [(f64, f64, f64, f64, f64); 3],
    posters_hi: Vec<RgbaImage>,
    posters_soft: Vec<RgbaImage>,
    card_mask_hi: GrayImage,
    grounds: Vec<RgbaImage>,
    labels: Vec<RgbaImage>,
    rich_palettes: Vec<Palette>,
    text_left: f64,
    dots_y: f64,
}

impl LayerCard {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let wf = f64::from(w);
        let hf = f64::from(h);
        let palettes = compute_palettes(&ctx);
        let field = wall_tooth((w, h), 14, 0.009, 0.005);

        let ph_init = hf * 0.875;
        let pw = (ph_init * 2.0 / 3.0).min(wf * 0.342);
        let ph = pw * 1.5;
        let card_cx = wf * 0.616;
        let card_cy = hf * 0.502;

        let poses = [
            (0.0, 0.0, -2.6, 1.00, 1.00),
            (0.086, 0.018, 4.4, 0.915, 0.84),
            (0.166, 0.040, 11.0, 0.835, 0.66),
        ];

        let mut key_spot = vec![0.0f32; (w * h) as usize];
        let mut pillar_glow = vec![0.0f32; (w * h) as usize];
        let mut diag_beam = vec![0.0f32; (w * h) as usize];
        let mut left_calm = vec![0.0f32; (w * h) as usize];
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        for y in 0..h as usize {
            let yn = y as f64 / hm1;
            let vert_vig = 1.0 - 0.18 * ((yn - 0.48).abs() / 0.52).powf(1.6);
            let py = (-(((yn - 0.50) / 0.68).powi(2))).exp();
            let diag_s = smooth((0.92 - yn) / 0.55);
            for x in 0..w as usize {
                let xn = x as f64 / wm1;
                let idx = y * w as usize + x;
                key_spot[idx] = ((-(((xn - 0.67) / 0.36).powi(2) + ((yn - 0.42) / 0.50).powi(2)))
                    .exp()
                    * 0.38) as f32;
                pillar_glow[idx] = ((-(((xn - 0.62) / 0.22).powi(2))).exp() * py * 0.16) as f32;
                diag_beam[idx] = ((-(((xn - 0.72 + (yn - 0.30) * 0.55) / 0.26).powi(2))).exp()
                    * diag_s
                    * 0.085) as f32;
                let lc = 0.56 + 0.44 * smooth((xn - 0.10) / 0.54);
                left_calm[idx] = (lc * vert_vig) as f32;
            }
        }

        let text_left = wf * 0.058;
        let text_w = wf * 0.340;
        let hi_w = (pw * 2.0).round().max(2.0) as u32;
        let hi_h = (ph * 2.0).round().max(2.0) as u32;
        let rad = (18.0 * s * 2.0).round().max(4.0) as f32;
        let base_mask_hi = rounded_mask(hi_w, hi_h, rad);
        let bevel_hi =
            directional_bevel_border(hi_w, hi_h, rad, (3.6 * s).max(2.0) as f32, 172.0, 36.0);
        let dark_rim_hi = border_layer(hi_w, hi_h, rad, [8, 9, 12, 125], (1.6 * s).max(1.0) as f32);

        let idx_sz = (30.0 * s).round().max(9.0) as f32;
        let tot_sz = (24.0 * s).round().max(8.0) as f32;

        let mut posters_hi = Vec::with_capacity(count);
        let mut posters_soft = Vec::with_capacity(count);
        let mut grounds = Vec::with_capacity(count);
        let mut labels = Vec::with_capacity(count);
        let mut rich_palettes = Vec::with_capacity(count);
        let mut dots_y = 0.0;

        for (index, p) in palettes.iter().enumerate() {
            let rich = palette_at(p.hue, p.vivid.max(0.78));
            rich_palettes.push(rich);
            let settled = settled_hue(rich.hue) != rich.hue;
            let rust = settled && (settled_hue(rich.hue) - 46.0).abs() < 1e-3;
            let hi_shift = if ctx.accent().is_some() {
                0.0
            } else if rust {
                -18.0
            } else if settled {
                0.0
            } else {
                26.0
            };
            let low_shift = if ctx.accent().is_some() || settled {
                0.0
            } else {
                -16.0
            };

            let gray = gaussian_blur_luma(
                &autocontrast_luma(&to_grayscale(&ctx.fit(index, (w, h), 0.5, true)), 1.0),
                (28.0 * s).max(2.0) as f32,
            );
            let c_low = rich.tone(0.105, 0.055, low_shift);
            let c_hi = rich.tone(0.36, 0.145, hi_shift);
            let mut ground = rgba_new(w, h);
            for (i, (dst, &gv)) in ground.pixels_mut().zip(gray.as_raw().iter()).enumerate() {
                let bg_f = (f32::from(gv) / 255.0) * 0.62;
                let lc = left_calm[i];
                for c in 0..3 {
                    let v = f32::from(c_low[c]) + (f32::from(c_hi[c]) - f32::from(c_low[c])) * bg_f;
                    dst.0[c] = (v * lc).clamp(0.0, 255.0) as u8;
                }
                dst.0[3] = 255;
            }
            alpha_composite(
                &mut ground,
                &rgba_from_alpha(rich.tone(0.58, 0.16, hi_shift), &key_spot, w, h),
            );
            alpha_composite(
                &mut ground,
                &rgba_from_alpha(rich.tone(0.72, 0.12, hi_shift), &pillar_glow, w, h),
            );
            alpha_composite(
                &mut ground,
                &rgba_from_alpha(rich.tone(0.86, 0.08, hi_shift), &diag_beam, w, h),
            );
            apply_grain(&mut ground, &field, 0.022, 0.0);
            grounds.push(ground);

            let poster_rgb = adjust_contrast(
                &poster_image(&ctx, index, (hi_w, hi_h), rich.tone(0.16, 0.04, 0.0)),
                1.04,
            );
            let mut card = poster_rgb.clone();
            alpha_composite(&mut card, &bevel_hi);
            alpha_composite(&mut card, &dark_rim_hi);
            put_alpha(&mut card, &base_mask_hi);
            posters_hi.push(card);

            let rt = rich.tone(0.15, 0.06, low_shift);
            let rear_tint = rgba_filled(hi_w, hi_h, [rt[0], rt[1], rt[2], 255]);
            let mut soft_card = gaussian_blur_rgba(
                &blend_rgba(&poster_rgb, &rear_tint, 0.22),
                (1.3 * s).max(0.6) as f32,
            );
            alpha_composite(&mut soft_card, &with_alpha(&bevel_hi, 0.55));
            alpha_composite(&mut soft_card, &dark_rim_hi);
            put_alpha(&mut soft_card, &base_mask_hi);
            posters_soft.push(soft_card);

            let mut lbl = rgba_new(w, h);
            let main = bounded_layout(&ctx, text_w, 460.0 * s, TitlePart::Main);
            let sub = if ctx.has_sub() {
                Some(bounded_layout(&ctx, text_w, 136.0 * s, TitlePart::Sub))
            } else {
                None
            };
            let gap = if sub.is_some() { 28.0 * s } else { 0.0 };
            let tot_h =
                f64::from(main.height) + gap + sub.as_ref().map_or(0.0, |sb| f64::from(sb.height));
            let top = (hf - tot_h) * 0.49 + ctx.title_offset_y();
            dots_y = top + tot_h + 48.0 * s;

            let bar_w = (108.0 * s).round().max(16.0) as u32;
            let bar_h = (4.5 * s).round().max(2.0) as u32;
            let bar_y = top - 34.0 * s;
            let bar = gradient_fill(
                &image::GrayImage::from_pixel(bar_w, bar_h, image::Luma([255])),
                rich.tone(0.96, 0.08, 0.0),
                rich.tone(0.56, 0.16, hi_shift),
            );
            drop_shadow(
                &mut lbl,
                &bar,
                text_left,
                bar_y,
                (10.0 * s) as f32,
                0.45,
                0.0,
                2.0 * s,
            );
            composite_at(&mut lbl, &bar, text_left, bar_y);

            let cur_num = format!("{:02}", index + 1);
            let idx_y = (bar_y - 16.0 * s) as f32;
            let c_num = rich.tone(0.96, 0.04, 0.0);
            let c_tot = rich.tone(0.76, 0.09, hi_shift);
            draw_text_rgba(
                &mut lbl,
                ctx.sub_font(),
                idx_sz,
                &cur_num,
                text_left as f32 + 1.0,
                idx_y + 1.0,
                0.0,
                [0, 0, 0, 140],
            );
            draw_text_rgba(
                &mut lbl,
                ctx.sub_font(),
                idx_sz,
                &cur_num,
                text_left as f32,
                idx_y,
                0.0,
                [c_num[0], c_num[1], c_num[2], 242],
            );
            let nw = tracked_width(ctx.sub_font(), idx_sz, &cur_num, 0.0);
            let tot_txt = format!("  /  {count:02}");
            draw_text_rgba(
                &mut lbl,
                ctx.sub_font(),
                tot_sz,
                &tot_txt,
                text_left as f32 + nw,
                idx_y,
                0.0,
                [c_tot[0], c_tot[1], c_tot[2], 175],
            );

            let t_layer = main.render(
                (w, h),
                text_left,
                top,
                TextAlign::Left,
                [255, 255, 255, 255],
                [255, 255, 255, 255],
                None,
            );
            let colored = gradient_fill(
                &get_alpha(&t_layer),
                rich.tone(0.985, 0.015, 0.0),
                rich.tone(0.84, 0.15, hi_shift),
            );
            drop_shadow(
                &mut lbl,
                &colored,
                0.0,
                0.0,
                (6.0 * s) as f32,
                0.55,
                2.0 * s,
                3.0 * s,
            );
            drop_shadow(
                &mut lbl,
                &colored,
                0.0,
                0.0,
                (26.0 * s) as f32,
                0.52,
                4.0 * s,
                8.0 * s,
            );
            alpha_composite(&mut lbl, &colored);

            if let Some(ref sb) = sub {
                let sf = rich.tone(0.87, 0.11, hi_shift);
                let sub_img = sb.render(
                    (w, h),
                    text_left,
                    top + f64::from(main.height) + gap,
                    TextAlign::Left,
                    [sf[0], sf[1], sf[2], 248],
                    [sf[0], sf[1], sf[2], 248],
                    Some(TextShadow {
                        color: [0, 0, 0, 155],
                        radius: (14.0 * s) as f32,
                        offset: (3.0 * s) as f32,
                    }),
                );
                alpha_composite(&mut lbl, &sub_img);
            }
            labels.push(lbl);
        }

        Self {
            w,
            h,
            s,
            count,
            card_cx,
            card_cy,
            poses,
            posters_hi,
            posters_soft,
            card_mask_hi: base_mask_hi,
            grounds,
            labels,
            rich_palettes,
            text_left,
            dots_y,
        }
    }

    fn pose_at(&self, slot: usize) -> (f64, f64, f64, f64, f64) {
        let (dx, dy, ang, sc, br) = self.poses[slot];
        (
            self.card_cx + dx * f64::from(self.w),
            self.card_cy + dy * f64::from(self.h),
            ang,
            sc,
            br,
        )
    }

    fn draw_dots(&self, canvas: &mut RgbaImage, current: usize, following: usize, t: f64) {
        let s = self.s;
        let mut dots = Canvas2d::new(self.w, self.h);
        let r = (4.2 * s).round().max(2.0);
        let mut dx = self.text_left;
        let dy = self.dots_y;
        let active_col = if t >= 0.5 {
            self.rich_palettes[following].tone(0.88, 0.15, 0.0)
        } else {
            self.rich_palettes[current].tone(0.88, 0.15, 0.0)
        };
        for k in 0..self.count {
            let lit =
                if k == current { 1.0 - t } else { 0.0 } + if k == following { t } else { 0.0 };
            let rw = r * (2.0 + 4.4 * lit);
            if lit > 0.25 {
                let pad = (2.5 * s).round().max(1.0);
                dots.fill_rounded_rect(
                    (dx - pad) as f32,
                    (dy - pad) as f32,
                    (rw + pad * 2.0) as f32,
                    (r * 2.0 + pad * 2.0) as f32,
                    (r + pad) as f32,
                    [true; 4],
                    [
                        active_col[0],
                        active_col[1],
                        active_col[2],
                        (48.0 * lit).round() as u8,
                    ],
                );
            }
            let alpha = (68.0 + 184.0 * lit).round() as u8;
            dots.fill_rounded_rect(
                dx as f32,
                dy as f32,
                rw as f32,
                (r * 2.0) as f32,
                r as f32,
                [true; 4],
                [active_col[0], active_col[1], active_col[2], alpha],
            );
            dx += rw + 10.0 * s;
        }
        alpha_composite(canvas, &dots.into_rgba());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_card(
        &self,
        canvas: &mut RgbaImage,
        index: usize,
        pose: (f64, f64, f64, f64, f64),
        alpha: f64,
        motion_blur: f64,
        rear_soft: f64,
        sheen_t: Option<f64>,
    ) {
        let (cx, cy, angle, scale, brightness) = pose;
        let idx = index % self.count;
        let mut card = if rear_soft > 0.35 {
            self.posters_soft[idx].clone()
        } else {
            self.posters_hi[idx].clone()
        };
        if brightness < 0.999 {
            card = adjust_brightness(&card, brightness.max(0.28));
        }
        if let Some(st) = sheen_t
            && let Some(sheen) =
                glass_sheen(card.dimensions(), &self.card_mask_hi, st, 1.0, 0.0, 0.14)
        {
            alpha_composite(&mut card, &sheen);
        }
        let turned = rotate_ccw_expand(&card, -angle);
        let out_w = ((f64::from(turned.width()) * scale * 0.5).round() as u32).max(2);
        let out_h = ((f64::from(turned.height()) * scale * 0.5).round() as u32).max(2);
        let mut final_img = resize_rgba(&turned, out_w, out_h, Resample::Lanczos);
        if motion_blur >= 2.0 {
            final_img = streak(&final_img, motion_blur, -motion_blur * 0.45, 5);
        }
        if alpha < 0.999 {
            final_img = with_alpha(&final_img, alpha);
        }
        let x = cx - f64::from(final_img.width()) * 0.5;
        let y = cy - f64::from(final_img.height()) * 0.5;
        drop_shadow(
            canvas,
            &final_img,
            x,
            y,
            (10.0 * self.s * scale) as f32,
            0.58 * alpha,
            -6.0 * self.s * scale,
            9.0 * self.s * scale,
        );
        drop_shadow(
            canvas,
            &final_img,
            x,
            y,
            (34.0 * self.s * scale) as f32,
            0.46 * alpha,
            4.0 * self.s * scale,
            20.0 * self.s * scale,
        );
        composite_at(canvas, &final_img, x, y);
    }
}

impl Cover for LayerCard {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, progress) = beat(phase, self.count, 1.55);
        let following = (current + 1) % self.count;
        let t = ease_in_out(progress);

        let mut canvas = if t <= 0.0 {
            self.grounds[current].clone()
        } else {
            blend_rgba(&self.grounds[current], &self.grounds[following], t)
        };

        if t <= 0.0 || self.count <= 1 {
            for slot in [2usize, 1, 0] {
                self.draw_card(
                    &mut canvas,
                    current + slot,
                    self.pose_at(slot),
                    1.0,
                    0.0,
                    if slot == 2 { 1.0 } else { 0.0 },
                    if slot == 0 { Some(0.14) } else { None },
                );
            }
            alpha_composite(&mut canvas, &self.labels[current]);
            self.draw_dots(&mut canvas, current, following, 0.0);
            return canvas;
        }

        let p0 = self.pose_at(0);
        let p1 = self.pose_at(1);
        let p2 = self.pose_at(2);
        let arc = (t * PI).sin();
        let fly = (
            lerp(p0.0, p2.0, t) + arc * f64::from(self.w) * 0.165,
            lerp(p0.1, p2.1, t) - arc * f64::from(self.h) * 0.140,
            lerp(p0.2, p2.2, t) + arc * 15.5,
            lerp(p0.3, p2.3, t) + arc * 0.032,
            lerp(p0.4, p2.4, t) + 0.08 * arc,
        );
        let blur_px = arc * 11.5 * self.s;

        let settle = ease_back(progress, 0.45);
        let c1 = (
            lerp(p1.0, p0.0, settle),
            lerp(p1.1, p0.1, settle),
            lerp(p1.2, p0.2, settle),
            lerp(p1.3, p0.3, settle),
            lerp(p1.4, p0.4, settle),
        );
        let c2 = (
            lerp(p2.0, p1.0, t),
            lerp(p2.1, p1.1, t),
            lerp(p2.2, p1.2, t),
            lerp(p2.3, p1.3, t),
            lerp(p2.4, p1.4, t),
        );
        let hero_sheen = if progress > 0.35 {
            Some(0.04 + 0.24 * progress)
        } else {
            None
        };

        if t < 0.5 {
            if self.count > 3 {
                self.draw_card(&mut canvas, current + 3, p2, t * 2.0, 0.0, 1.0, None);
            }
            self.draw_card(&mut canvas, current + 2, c2, 1.0, 0.0, 1.0 - t, None);
            self.draw_card(&mut canvas, current + 1, c1, 1.0, 0.0, 0.0, hero_sheen);
            self.draw_card(&mut canvas, current, fly, 1.0, blur_px, 0.0, None);
        } else {
            if self.count == 3 {
                self.draw_card(
                    &mut canvas,
                    current,
                    fly,
                    1.0,
                    blur_px * 0.55,
                    (t - 0.5) * 2.0,
                    None,
                );
            } else {
                self.draw_card(
                    &mut canvas,
                    current,
                    fly,
                    (1.0 - (t - 0.5) * 2.0).max(0.0),
                    blur_px * 0.55,
                    1.0,
                    None,
                );
                self.draw_card(
                    &mut canvas,
                    current + 3,
                    p2,
                    ((t - 0.5) * 2.0 + 0.3).min(1.0),
                    0.0,
                    1.0,
                    None,
                );
            }
            self.draw_card(
                &mut canvas,
                current + 2,
                c2,
                1.0,
                0.0,
                (0.8 - t).max(0.0),
                None,
            );
            self.draw_card(&mut canvas, current + 1, c1, 1.0, 0.0, 0.0, hero_sheen);
        }

        alpha_composite(&mut canvas, &with_alpha(&self.labels[current], 1.0 - t));
        alpha_composite(&mut canvas, &with_alpha(&self.labels[following], t));
        self.draw_dots(&mut canvas, current, following, t);
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, progress) = beat(phase, self.count, 1.55);
        if progress <= 0.0 {
            Some(0x0E00_0000 | current as u64)
        } else if progress >= 1.0 - 1e-7 {
            Some(0x0E00_0000 | ((current + 1) % self.count) as u64)
        } else {
            None
        }
    }
}
