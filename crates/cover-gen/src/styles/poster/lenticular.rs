//! Style 9: `百叶` (Lenticular) — 3D curved vertical slats with tritone backdrop and slatted flip.

use std::f64::consts::PI;

use image::RgbaImage;

use super::Palette;
use super::beat;
use super::bounded_layout;
use super::calm_mask;
use super::compute_palettes;
use super::gradient_fill;
use super::ink;
use super::palette_at;
use super::poster_image;
use super::poster_size;
use super::put_poster;
use super::settled_hue;
use crate::canvas::Canvas2d;
use crate::color::oklch;
use crate::filter::adjust_brightness;
use crate::filter::autocontrast_luma;
use crate::filter::gaussian_blur_luma;
use crate::filter::to_grayscale;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::drop_shadow;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::clamp01;
use crate::styles::ease_in_out;
use crate::styles::smooth;
use crate::text::layout::TextAlign;
use crate::text::layout::TextShadow;
use crate::text::layout::TitlePart;
use crate::warp::rotate_90_ccw;
use crate::warp::warp_onto;

const SLATS: usize = 12;

pub struct Lenticular {
    w: u32,
    h: u32,
    count: usize,
    palettes: Vec<Palette>,
    stills: Vec<RgbaImage>,
}

impl Lenticular {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let palettes = compute_palettes(&ctx);
        let mut stills = Vec::with_capacity(count);

        let wf = f64::from(w);
        let hf = f64::from(h);
        let slat_w = wf / SLATS as f64;
        let gap = (2.0 * s).round().max(1.0) as usize;
        let lip = (1.5 * s).round().max(1.0) as usize;

        // Precompute per-column slat lighting, scrim, blur mix, and diagonal sheen band.
        let mut u_col = vec![0.0f64; w as usize];
        let mut light_col = vec![0.0f64; w as usize];
        let mut w_mix = vec![0.0f32; w as usize];
        let mut right_mix = vec![0.0f32; w as usize];
        for x in 0..w as usize {
            let u = 1.0 - x as f64 / wf;
            let local = (x as f64 % slat_w) / slat_w;
            let slat = 1.0 + 0.11 * (1.0 - local).powi(2) - 0.24 * local.powi(3);
            let scrim = 0.86 - 0.3 * smooth((u - 0.42) / 0.5);
            u_col[x] = u;
            light_col[x] = slat * scrim;
            w_mix[x] = smooth((u - 0.50) / 0.30) as f32;
            right_mix[x] = (0.18 * smooth((u - 0.42) / 0.5)) as f32;
        }

        for (index, &palette) in palettes.iter().enumerate().take(count) {
            let rich = palette_at(palette.hue, palette.vivid.max(0.72));
            let settled = settled_hue(rich.hue) != rich.hue;
            let rust = settled && (settled_hue(rich.hue) - 46.0).abs() < 1e-3;
            let low_shift = if ctx.accent().is_some() || settled {
                0.0
            } else {
                -22.0
            };
            let high_shift = if ctx.accent().is_some() {
                0.0
            } else if rust {
                -18.0
            } else if settled {
                0.0
            } else {
                26.0
            };
            let title_shift = if ctx.accent().is_some() {
                0.0
            } else if rust {
                -24.0
            } else if settled {
                0.0
            } else {
                35.0
            };

            let (pw, ph) = poster_size(&ctx, index, 860.0 * s, 760.0 * s);
            let x_pos = wf - 170.0 * s - f64::from(pw);
            let y_pos = (hf - f64::from(ph)) * 0.5;
            let rule_w = (12.0 * s).round().max(2.0) as u32;
            let rule_gap = 44.0 * s;
            let rule_x = 150.0 * s;
            let text_left = rule_x + f64::from(rule_w) + rule_gap;
            let text_right = x_pos - 110.0 * s;
            let max_width = (text_right - text_left).max(1.0);

            let main = bounded_layout(&ctx, max_width, 510.0 * s, TitlePart::Main);
            let sub = if ctx.has_sub() {
                Some(bounded_layout(&ctx, max_width, 150.0 * s, TitlePart::Sub))
            } else {
                None
            };
            let text_gap = 30.0 * s;
            let total_h = f64::from(main.height)
                + sub
                    .as_ref()
                    .map_or(0.0, |sb| text_gap + f64::from(sb.height));
            let top = (hf - total_h) * 0.5;

            let title_left = rich.tone(0.93, 0.06, 0.0);
            let title_right = rich.tone(0.82, 0.15, title_shift);
            let main_layer = main.render(
                (w, h),
                text_left,
                top,
                TextAlign::Left,
                [255, 255, 255, 255],
                [255, 255, 255, 255],
                None,
            );
            let main_alpha = crate::gfx::get_alpha(&main_layer);
            let colored = gradient_fill(&main_alpha, title_left, title_right);
            let title_ink = ink(&colored);
            let mut boxes = Vec::new();
            if let Some((ref ti, tx, ty)) = title_ink {
                boxes.push((
                    f64::from(tx),
                    f64::from(ty),
                    f64::from(tx) + f64::from(ti.width()),
                    f64::from(ty) + f64::from(ti.height()),
                ));
            }

            let shadow = Some(TextShadow {
                color: [0, 0, 0, 150],
                radius: (22.0 * s) as f32,
                offset: (4.0 * s) as f32,
            });
            let mut caption_ink = None;
            let mut caption_layer = None;
            if let Some(ref sb) = sub {
                let sub_y = top + f64::from(main.height) + text_gap;
                let sf = rich.tone(0.86, 0.12, 0.0);
                let sf4 = [sf[0], sf[1], sf[2], 255];
                let plain = sb.render((w, h), text_left, sub_y, TextAlign::Left, sf4, sf4, None);
                caption_ink = ink(&plain);
                caption_layer =
                    Some(sb.render((w, h), text_left, sub_y, TextAlign::Left, sf4, sf4, shadow));
            }

            let mut rule_img = None;
            let mut rule_top = 0.0;
            if let Some((ref ti, _tx, ty)) = title_ink {
                rule_top = f64::from(ty);
                let rule_bottom = if let Some((ref ci, _, cy)) = caption_ink {
                    f64::from(cy) + f64::from(ci.height())
                } else {
                    rule_top + f64::from(ti.height())
                };
                let rule_h = ((rule_bottom - rule_top).round() as u32).max(1);
                let rmask = image::GrayImage::from_pixel(rule_h, rule_w, image::Luma([255]));
                let grad = gradient_fill(&rmask, title_left, title_right);
                rule_img = Some(rotate_90_ccw(&grad));
                boxes.push((
                    rule_x.round(),
                    rule_top.round(),
                    rule_x.round() + f64::from(rule_w),
                    rule_top.round() + f64::from(rule_h),
                ));
            }
            if let Some((ref ci, cx, cy)) = caption_ink {
                boxes.push((
                    f64::from(cx),
                    f64::from(cy),
                    f64::from(cx) + f64::from(ci.width()),
                    f64::from(cy) + f64::from(ci.height()),
                ));
            }

            let bg_raw = ctx.fit(index, (w, h), 0.5, true);
            let gray = autocontrast_luma(&to_grayscale(&bg_raw), 1.0);
            let sharp = gaussian_blur_luma(&gray, (4.0 * s).max(0.5) as f32);
            let soft = gaussian_blur_luma(&gray, (20.0 * s).max(1.0) as f32);
            let calm = calm_mask((w, h), &boxes, 60.0 * s, (110.0 * s) as f32);

            let s0 = rich.tone(0.15, 0.08, low_shift);
            let s1 = rich.tone(0.40, 0.19, 0.0);
            let s2 = rich.tone(0.74, 0.16, high_shift);
            let stops = [
                [f32::from(s0[0]), f32::from(s0[1]), f32::from(s0[2])],
                [f32::from(s1[0]), f32::from(s1[1]), f32::from(s1[2])],
                [f32::from(s2[0]), f32::from(s2[1]), f32::from(s2[2])],
            ];

            let mut data = vec![0.0f32; (w * h * 3) as usize];
            let sharp_raw = sharp.as_raw();
            let soft_raw = soft.as_raw();
            for y in 0..h as usize {
                let vertical = 1.05 - 0.13 * (y as f64 / hf);
                let yn = y as f64 / hf;
                for x in 0..w as usize {
                    let i = y * w as usize + x;
                    let vs = f32::from(sharp_raw[i]) / 255.0;
                    let vf = f32::from(soft_raw[i]) / 255.0;
                    let wm = w_mix[x];
                    let val = vs * (1.0 - wm) + vf * wm;
                    let rm = right_mix[x];
                    let cm = 0.40 * calm[i];
                    let light = (light_col[x] * vertical) as f32;
                    let d = (1.0 - x as f64 / wf - 0.47) + (yn - 0.5) * 0.35;
                    let band = (0.045 * (-(d / 0.16).powi(2)).exp()) as f32;

                    for c in 0..3 {
                        let mut px = if val < 0.55 {
                            let t = (val / 0.55).clamp(0.0, 1.0);
                            stops[0][c] + (stops[1][c] - stops[0][c]) * t
                        } else {
                            let t = ((val - 0.55) / 0.45).clamp(0.0, 1.0);
                            stops[1][c] + (stops[2][c] - stops[1][c]) * t
                        };
                        px = px * (1.0 - rm) + stops[0][c] * rm;
                        px = px * (1.0 - cm) + stops[0][c] * cm;
                        px *= light;
                        data[i * 3 + c] = px + (255.0 - px) * band;
                    }
                }
            }

            // Slat gaps and specular lips.
            for strip in 1..SLATS {
                let cx = ((strip as f64 * slat_w).round() as usize).min(w as usize);
                let gx0 = cx.saturating_sub(gap);
                let lx1 = (cx + lip).min(w as usize);
                for y in 0..h as usize {
                    for x in gx0..cx {
                        let i = (y * w as usize + x) * 3;
                        data[i] *= 0.5;
                        data[i + 1] *= 0.5;
                        data[i + 2] *= 0.5;
                    }
                    for x in cx..lx1 {
                        let i = (y * w as usize + x) * 3;
                        data[i] = data[i] * 1.10 + 12.0;
                        data[i + 1] = data[i + 1] * 1.10 + 12.0;
                        data[i + 2] = data[i + 2] * 1.10 + 12.0;
                    }
                }
            }

            let mut canvas = crate::gfx::rgba_new(w, h);
            for (dst, rgb) in canvas.pixels_mut().zip(data.as_chunks::<3>().0) {
                dst.0 = [
                    rgb[0].clamp(0.0, 255.0) as u8,
                    rgb[1].clamp(0.0, 255.0) as u8,
                    rgb[2].clamp(0.0, 255.0) as u8,
                    255,
                ];
            }

            let glow_x = x_pos + f64::from(pw) * 0.5;
            let glow_y = hf * 0.5;
            let mut glow = vec![0.0f32; (w * h) as usize];
            for y in 0..h as usize {
                let dy = (y as f64 - glow_y) / (f64::from(ph) * 0.7);
                for x in 0..w as usize {
                    let dx = (x as f64 - glow_x) / (f64::from(pw) * 0.95);
                    glow[y * w as usize + x] = ((-(dx * dx + dy * dy)).exp() * 0.5) as f32;
                }
            }
            alpha_composite(
                &mut canvas,
                &rgba_from_alpha(rich.tone(0.66, 0.15, 0.0), &glow, w, h),
            );

            let mut poster = poster_image(&ctx, index, (pw, ph), palette.block);
            let mut border = Canvas2d::new(pw, ph);
            let bw = (2.0 * s).round().max(1.0) as f32;
            border.stroke_rounded_rect(
                bw * 0.5,
                bw * 0.5,
                (pw as f32 - bw).max(1.0),
                (ph as f32 - bw).max(1.0),
                0.0,
                [false; 4],
                [GHOST_WHITE[0], GHOST_WHITE[1], GHOST_WHITE[2], 70],
                bw,
            );
            alpha_composite(&mut poster, &border.into_rgba());
            drop_shadow(
                &mut canvas,
                &poster,
                x_pos,
                y_pos,
                (9.0 * s) as f32,
                0.5,
                0.0,
                6.0 * s,
            );
            put_poster(
                &mut canvas,
                &poster,
                x_pos,
                y_pos,
                (46.0 * s) as f32,
                0.55,
                26.0 * s,
            );

            drop_shadow(
                &mut canvas,
                &colored,
                0.0,
                0.0,
                (22.0 * s) as f32,
                0.6,
                4.0 * s,
                4.0 * s,
            );
            alpha_composite(&mut canvas, &colored);
            if let Some(ref rule) = rule_img {
                drop_shadow(
                    &mut canvas,
                    rule,
                    rule_x,
                    rule_top,
                    (14.0 * s) as f32,
                    0.5,
                    3.0 * s,
                    3.0 * s,
                );
                composite_at(&mut canvas, rule, rule_x, rule_top);
            }
            if let Some(ref cl) = caption_layer {
                alpha_composite(&mut canvas, cl);
            }
            stills.push(canvas);
        }

        Self {
            w,
            h,
            count,
            palettes,
            stills,
        }
    }
}

impl Cover for Lenticular {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, progress) = beat(phase, self.count, 1.1);
        if progress == 0.0 {
            return self.stills[current].clone();
        }
        let following = (current + 1) % self.count;
        if progress >= 1.0 - 1e-7 {
            return self.stills[following].clone();
        }
        let bg = self.palettes[current].tone(0.12, 0.05, 0.0);
        let mut canvas = rgba_filled(self.w, self.h, [bg[0], bg[1], bg[2], 255]);
        let wf = f64::from(self.w);
        let hf = f64::from(self.h);

        for index in 0..SLATS {
            let left = (index as f64 * wf / SLATS as f64).round() as u32;
            let right = ((index + 1) as f64 * wf / SLATS as f64).round() as u32;
            let local = clamp01((progress * 1.1 - index as f64 * 0.65 / (SLATS - 1) as f64) / 0.45);
            if local == 0.0 || local == 1.0 {
                let src = &self.stills[if local == 0.0 { current } else { following }];
                let strip = crop_rgba(src, left, 0, right, self.h);
                composite_at(&mut canvas, &strip, f64::from(left), 0.0);
                continue;
            }
            let theta = PI * ease_in_out(local);
            let width = f64::from(right - left) * theta.cos().abs();
            if width < 0.4 {
                continue;
            }
            let front = theta < PI * 0.5;
            let src = &self.stills[if front { current } else { following }];
            let strip = crop_rgba(src, left, 0, right, self.h);
            let brightness = if front {
                1.0 + 0.3 * (2.0 * theta).sin() - 0.35 * theta.sin().powi(2)
            } else {
                1.0 - 0.45 * theta.sin()
            };
            let lit = adjust_brightness(&strip, brightness);
            let center = f64::from(left + right) * 0.5;
            let ext = hf * 0.02 * theta.sin();
            let quad = [
                (center - width * 0.5, if front { -ext } else { 0.0 }),
                (center + width * 0.5, if front { 0.0 } else { -ext }),
                (center + width * 0.5, if front { hf } else { hf + ext }),
                (center - width * 0.5, if front { hf + ext } else { hf }),
            ];
            warp_onto(&mut canvas, &lit, quad, 2);
        }
        let _ = oklch;
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, progress) = beat(phase, self.count, 1.1);
        if progress == 0.0 {
            Some(0x0900_0000 | current as u64)
        } else if progress >= 1.0 - 1e-7 {
            Some(0x0900_0000 | ((current + 1) % self.count) as u64)
        } else {
            None
        }
    }
}
