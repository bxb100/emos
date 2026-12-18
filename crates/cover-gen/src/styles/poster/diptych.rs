//! Style 10: `对开` (Diptych) — scissor-split left poster & right OKLCH duotone panel.

use image::GrayImage;
use image::Luma;
use image::RgbaImage;

use super::beat;
use super::bounded_layout;
use super::calm_mask;
use super::gradient_fill;
use super::hue_distance;
use super::ink;
use super::palette_from;
use crate::canvas::Canvas2d;
use crate::color::oklch;
use crate::color::oklch_array;
use crate::color::rgb_to_hsv;
use crate::filter::adjust_brightness;
use crate::filter::autocontrast_luma;
use crate::filter::gaussian_blur_luma;
use crate::filter::streak;
use crate::filter::to_grayscale;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::crop_rgba;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::clamp01;
use crate::styles::ease_in_out;
use crate::styles::ease_out;
use crate::styles::smooth;
use crate::text::layout::TextAlign;
use crate::text::layout::TitlePart;

const GAP_DEG: f64 = 50.0;
const PARALLAX: f64 = 0.28;
const LIGHT_HUE: (f64, f64) = (65.0, 135.0);

pub struct Diptych {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    left_w: u32,
    panel_w: u32,
    hues: Vec<f64>,
    vivids: Vec<f64>,
    light: Vec<bool>,
    text_x: f64,
    dots_y: f64,
    posters: Vec<RgbaImage>,
    panels: Vec<RgbaImage>,
    lines: Vec<Vec<(RgbaImage, f64, f64)>>,
    slabs: Vec<RgbaImage>,
    stills: Vec<RgbaImage>,
}

impl Diptych {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let left_w = ((f64::from(h) * 2.0 / 3.0).round() as u32)
            .max(1)
            .min(w - 1);
        let panel_w = w - left_w;

        let (hues, vivids) = Self::choose_hues(&ctx);
        let light: Vec<bool> = hues
            .iter()
            .map(|&hue| {
                let hm = hue.rem_euclid(360.0);
                hm >= LIGHT_HUE.0 && hm < LIGHT_HUE.1
            })
            .collect();

        let text_x = f64::from(left_w) + 132.0 * s;
        let text_w = (f64::from(w) - text_x - 120.0 * s).max(1.0);
        let main = bounded_layout(&ctx, text_w, 540.0 * s, TitlePart::Main);
        let sub = if ctx.has_sub() {
            Some(bounded_layout(&ctx, text_w, 170.0 * s, TitlePart::Sub))
        } else {
            None
        };
        let bar_h = (10.0 * s).round().max(2.0) as u32;
        let bar_w = (92.0 * s).round().max(4.0) as u32;
        let bar_gap = 52.0 * s;
        let gap = if sub.is_some() {
            ctx.title_spacing_px()
        } else {
            0.0
        };
        let total = f64::from(bar_h)
            + bar_gap
            + f64::from(main.height)
            + gap
            + sub.as_ref().map_or(0.0, |sb| f64::from(sb.height));
        let top = (f64::from(h) - total) * 0.5 - 18.0 * s;
        let dots_y = f64::from(h) - 118.0 * s;

        let bar_x = text_x.round();
        let bar_top = top.round();
        let mut boxes = vec![(
            bar_x,
            bar_top,
            bar_x + f64::from(bar_w),
            bar_top + f64::from(bar_h),
        )];
        let m_probe = main.render(
            (w, h),
            text_x,
            top + f64::from(bar_h) + bar_gap,
            TextAlign::Left,
            [255, 255, 255, 255],
            [255, 255, 255, 255],
            None,
        );
        if let Some((img, tx, ty)) = ink(&m_probe) {
            boxes.push((
                f64::from(tx),
                f64::from(ty),
                f64::from(tx + img.width() as i32),
                f64::from(ty + img.height() as i32),
            ));
        }
        if let Some(ref sb) = sub {
            let s_probe = sb.render(
                (w, h),
                text_x,
                top + f64::from(bar_h) + bar_gap + f64::from(main.height) + gap,
                TextAlign::Left,
                [255, 255, 255, 255],
                [255, 255, 255, 255],
                None,
            );
            if let Some((img, sx, sy)) = ink(&s_probe) {
                boxes.push((
                    f64::from(sx),
                    f64::from(sy),
                    f64::from(sx + img.width() as i32),
                    f64::from(sy + img.height() as i32),
                ));
            }
        }
        let calm_full = calm_mask((w, h), &boxes, 70.0 * s, (90.0 * s) as f32);
        let mut calm_panel = vec![0.0f32; (panel_w * h) as usize];
        for y in 0..h as usize {
            for x in 0..panel_w as usize {
                calm_panel[y * panel_w as usize + x] =
                    calm_full[y * w as usize + left_w as usize + x];
            }
        }

        let mut posters = Vec::with_capacity(count);
        let mut panels = Vec::with_capacity(count);
        let mut lines = Vec::with_capacity(count);

        for index in 0..count {
            let mut poster = ctx.fit(index, (left_w, h), 0.5, false);
            let edge_w = (2.0 * s).round().max(1.0) as u32;
            for y in 0..h {
                for x in left_w.saturating_sub(edge_w)..left_w {
                    let p = poster.get_pixel_mut(x, y);
                    for ch in &mut p.0[..3] {
                        *ch = (f32::from(*ch) * 0.82 + 255.0 * 0.18).clamp(0.0, 255.0) as u8;
                    }
                }
            }
            posters.push(poster);
            panels.push(Self::build_panel(
                &ctx,
                index,
                panel_w,
                h,
                &hues,
                &vivids,
                &light,
                &calm_panel,
            ));

            let is_light = light[index];
            let tone = |l: f64, c: f64, sh: f64| -> [u8; 3] {
                oklch(l, c * vivids[index], (hues[index] + sh).rem_euclid(360.0))
            };
            let bar_mask = GrayImage::from_pixel(bar_w, bar_h, Luma([255]));
            let (b0, b1) = if is_light {
                (tone(0.42, 0.14, 0.0), tone(0.55, 0.18, 28.0))
            } else {
                (tone(0.93, 0.08, 0.0), tone(0.80, 0.16, 28.0))
            };
            let bar = gradient_fill(&bar_mask, b0, b1);
            let mut item_lines = vec![(bar, text_x, top)];

            let mf = if is_light {
                tone(0.25, 0.05, 0.0)
            } else {
                tone(0.975, 0.022, 0.0)
            };
            let mf4 = [mf[0], mf[1], mf[2], 255];
            let m_img = main.render(
                (w, h),
                text_x,
                top + f64::from(bar_h) + bar_gap,
                TextAlign::Left,
                mf4,
                mf4,
                None,
            );
            if let Some((img, x, y)) = ink(&m_img) {
                item_lines.push((img, f64::from(x), f64::from(y)));
            }
            if let Some(ref sb) = sub {
                let sf = if is_light {
                    tone(0.40, 0.09, 20.0)
                } else {
                    tone(0.86, 0.10, 20.0)
                };
                let sf4 = [sf[0], sf[1], sf[2], 255];
                let s_img = sb.render(
                    (w, h),
                    text_x,
                    top + f64::from(bar_h) + bar_gap + f64::from(main.height) + gap,
                    TextAlign::Left,
                    sf4,
                    sf4,
                    None,
                );
                if let Some((img, x, y)) = ink(&s_img) {
                    item_lines.push((img, f64::from(x), f64::from(y)));
                }
            }
            lines.push(item_lines);
        }

        let mut this = Self {
            w,
            h,
            s,
            count,
            left_w,
            panel_w,
            hues,
            vivids,
            light,
            text_x,
            dots_y,
            posters,
            panels,
            lines,
            slabs: Vec::new(),
            stills: Vec::new(),
        };

        this.slabs = (0..count).map(|i| this.slab(i, 0.0)).collect();
        for index in 0..count {
            let mut canvas = crate::gfx::rgba_new(w, h);
            composite_at(&mut canvas, &this.posters[index], 0.0, 0.0);
            composite_at(&mut canvas, &this.slabs[index], f64::from(left_w), 0.0);
            this.stills.push(canvas);
        }
        this
    }

    fn choose_hues(ctx: &CoverContext) -> (Vec<f64>, Vec<f64>) {
        if let Some(acc) = ctx.accent() {
            let (h, s, _) = rgb_to_hsv(acc);
            let hue = palette_from(Some((h, s))).hue;
            return (vec![hue; ctx.count], vec![0.85; ctx.count]);
        }
        let peaks: Vec<Vec<(f64, f64, f64)>> = (0..ctx.count)
            .map(|i| ctx.picture(i).pick(2.0 / 3.0, false).hue_peaks(3))
            .collect();
        let vivids: Vec<f64> = peaks
            .iter()
            .map(|p| {
                if p.is_empty() {
                    0.8
                } else {
                    clamp01((p[0].1 - 0.12) / 0.5).clamp(0.72, 1.0)
                }
            })
            .collect();
        let mut hues: Vec<f64> = Vec::with_capacity(ctx.count);
        for (i, options) in peaks.iter().enumerate() {
            let mut avoid = Vec::new();
            if let Some(&last) = hues.last() {
                avoid.push(last);
            }
            if i == ctx.count - 1 && ctx.count >= 3 {
                avoid.push(hues[0]);
            }
            if let Some(&(fit_h, _, _)) = options
                .iter()
                .find(|&&(h, _, _)| avoid.iter().all(|&a| hue_distance(h, a) >= GAP_DEG))
            {
                hues.push(fit_h);
                continue;
            }
            let want = options.first().map_or_else(
                || {
                    hues.last()
                        .map_or(250.0, |&h| (h + 150.0).rem_euclid(360.0))
                },
                |&(h, _, _)| h,
            );
            let light_before = hues.last().is_some_and(|&h| {
                h.rem_euclid(360.0) >= LIGHT_HUE.0 && h.rem_euclid(360.0) < LIGHT_HUE.1
            });
            let best = (0..360)
                .step_by(5)
                .map(|step| (want + step as f64).rem_euclid(360.0))
                .filter(|&h| avoid.iter().all(|&a| hue_distance(h, a) >= GAP_DEG))
                .min_by(|&a, &b| {
                    let cost = |h: f64| {
                        let hm = h.rem_euclid(360.0);
                        let pen = if light_before && hm >= LIGHT_HUE.0 && hm < LIGHT_HUE.1 {
                            30.0
                        } else {
                            0.0
                        };
                        hue_distance(h, want) + pen
                    };
                    cost(a).total_cmp(&cost(b))
                })
                .unwrap_or(want);
            hues.push(best);
        }
        (hues, vivids)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_panel(
        ctx: &CoverContext,
        index: usize,
        w: u32,
        h: u32,
        hues: &[f64],
        vivids: &[f64],
        light: &[bool],
        calm: &[f32],
    ) -> RgbaImage {
        let s = ctx.s;
        let pic_raw = ctx.fit(index, (w, h), 0.5, true);
        let clean = ctx
            .picture(index)
            .pick(f64::from(w) / f64::from(h), true)
            .aspect
            > 1.15;
        let blur_r = ((if clean { 3.5 } else { 18.0 }) * s).max(0.6) as f32;
        let gray = gaussian_blur_luma(&autocontrast_luma(&to_grayscale(&pic_raw), 1.0), blur_r);
        let gray_f: Vec<f32> = gray
            .as_raw()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .collect();
        let mean: f32 = gray_f.iter().sum::<f32>() / gray_f.len().max(1) as f32;

        let hue = hues[index] as f32;
        let mut vivid = vivids[index] as f32;
        let is_light = light[index];
        let hm = hue.rem_euclid(360.0);
        let is_orange = !is_light && (25.0..65.0).contains(&hm);
        if is_orange {
            vivid = vivid.max(0.9);
        }
        let seam = if is_light { 0.24f32 } else { 0.50f32 };

        let n = (w * h) as usize;
        let mut ls = vec![0.0f32; n];
        let mut cs = vec![0.0f32; n];
        let mut hs = vec![0.0f32; n];
        let wf = w as f32;
        let hf = h as f32;

        for y in 0..h as usize {
            let yf = y as f32 / hf;
            for x in 0..w as usize {
                let xf = x as f32 / wf;
                let idx = y * w as usize + x;
                let glow = (-(((xf - 0.18).powi(2) / 0.10) + ((yf - 0.30).powi(2) / 0.14))).exp();
                let base = (0.76 - 0.46 * yf - 0.22 * xf + 0.10 * glow).clamp(0.0, 1.0);
                let mut amt = if is_light { 0.26f32 } else { 0.50f32 };
                amt *= (1.0 - 0.8 * calm[idx])
                    * (0.55 + 0.45 * smooth((f64::from(xf) - 0.15) / 0.6) as f32);
                let lum = (base + amt * (gray_f[idx] - mean)).clamp(0.0, 1.0);
                if is_light {
                    ls[idx] = 0.83 + 0.11 * lum;
                    cs[idx] = (0.115 + 0.07 * lum) * vivid;
                } else if is_orange {
                    ls[idx] = 0.34 + 0.27 * lum;
                    cs[idx] = (0.085 + 0.09 * lum) * vivid;
                } else {
                    ls[idx] = 0.22 + 0.31 * lum;
                    cs[idx] = (0.07 + 0.10 * lum) * vivid;
                }
                hs[idx] = hue + (lum - 0.5) * 24.0;
            }
        }

        let rgbs = oklch_array(&ls, &cs, &hs);
        let mut out = crate::gfx::rgba_new(w, h);
        let s1 = (9.0 * s).max(1.0) as f32;
        let s2 = (64.0 * s).max(1.0) as f32;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let px = x as f32;
                let shadow_mul = 1.0 - seam * (0.55 * (-px / s1).exp() + 0.45 * (-px / s2).exp());
                let c = rgbs[y * w as usize + x];
                out.put_pixel(
                    x as u32,
                    y as u32,
                    image::Rgba([
                        (f32::from(c[0]) * shadow_mul).clamp(0.0, 255.0) as u8,
                        (f32::from(c[1]) * shadow_mul).clamp(0.0, 255.0) as u8,
                        (f32::from(c[2]) * shadow_mul).clamp(0.0, 255.0) as u8,
                        255,
                    ]),
                );
            }
        }
        out
    }

    fn tone(&self, index: usize, lightness: f64, chroma: f64, shift: f64) -> [u8; 3] {
        let i = index % self.count;
        oklch(
            lightness,
            chroma * self.vivids[i],
            (self.hues[i] + shift).rem_euclid(360.0),
        )
    }

    fn slab(&self, index: usize, lag: f64) -> RgbaImage {
        let s = self.s;
        let mut slab = self.panels[index].clone();
        let lines = &self.lines[index];
        for (number, (layer, x_pos, y_pos)) in lines.iter().enumerate() {
            let delay = lag * (120.0 + 80.0 * (lines.len() - 1 - number) as f64) * s;
            composite_at(
                &mut slab,
                layer,
                x_pos - f64::from(self.left_w),
                y_pos + delay,
            );
        }
        if self.count > 1 {
            let mut dots = Canvas2d::new(self.panel_w, self.h);
            let short = 34.0 * s;
            let long = 104.0 * s;
            let gap = 14.0 * s;
            let height = (5.0 * s).round().max(2.0);
            let mut pen = self.text_x - f64::from(self.left_w);
            let grow = 1.0 - lag;
            for number in 0..self.count {
                let lit = if number == index { grow } else { 0.0 };
                let width = short + (long - short) * lit;
                let fill = if self.light[index] {
                    self.tone(index, 0.68 - 0.40 * lit, 0.04 + 0.05 * lit, 0.0)
                } else {
                    self.tone(index, 0.6 + 0.36 * lit, 0.05 + 0.07 * lit, 0.0)
                };
                dots.fill_rounded_rect(
                    pen as f32,
                    self.dots_y as f32,
                    width as f32,
                    height as f32,
                    (height * 0.5) as f32,
                    [true; 4],
                    [fill[0], fill[1], fill[2], 255],
                );
                pen += width + gap;
            }
            alpha_composite(&mut slab, &dots.into_rgba());
        }
        slab
    }
}

impl Cover for Diptych {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, progress) = beat(phase, self.count, 1.45);
        if progress == 0.0 {
            return self.stills[current].clone();
        }
        let following = (current + 1) % self.count;
        if progress >= 1.0 - 1e-7 {
            return self.stills[following].clone();
        }
        let s = self.s;
        let h = self.h;
        let l = self.left_w;
        let p = self.panel_w;
        let mut canvas = rgba_filled(self.w, h, [0, 0, 0, 255]);
        let shadow_h = (80.0 * s).round().max(1.0) as u32;

        // Left: incoming poster wipes top-down; old poster recedes down and dims.
        let a = ease_in_out(clamp01(progress / 0.8));
        let old_l = adjust_brightness(&self.posters[current], 1.0 - 0.6 * a);
        let shift_l = (f64::from(h) * PARALLAX * a).round() as u32;
        if h > shift_l {
            let cropped = crop_rgba(&old_l, 0, 0, l, h - shift_l);
            composite_at(&mut canvas, &cropped, 0.0, f64::from(shift_l));
        }
        let edge = (f64::from(h) * a).round() as u32;
        if edge > 0 {
            let mut ramp = Vec::with_capacity((l * shadow_h) as usize);
            for y in 0..shadow_h {
                let val = (0.6 * (1.0 - y as f64 / (shadow_h - 1).max(1) as f64)) as f32;
                for _ in 0..l {
                    ramp.push(val);
                }
            }
            composite_at(
                &mut canvas,
                &rgba_from_alpha([0, 0, 0], &ramp, l, shadow_h),
                0.0,
                f64::from(edge),
            );
            let layer = crop_rgba(&self.posters[following], 0, h - edge, l, h);
            let velocity = f64::from(h) * (ease_in_out(clamp01((progress + 1.0 / 30.0) / 0.8)) - a);
            let streaked = streak(&layer, 0.0, (velocity * 0.22).min(34.0 * s), 5);
            composite_at(&mut canvas, &streaked, 0.0, 0.0);
        }

        // Right: new slab rises bottom-up with staggered text lag.
        let b = ease_in_out(clamp01((progress - 0.12) / 0.8));
        let old_r = adjust_brightness(&self.slabs[current], 1.0 - 0.55 * b);
        let lift = (f64::from(h) * PARALLAX * b).round() as u32;
        if h > lift {
            let cropped = crop_rgba(&old_r, 0, lift, p, h);
            composite_at(&mut canvas, &cropped, f64::from(l), 0.0);
        }
        let top = (f64::from(h) * (1.0 - b)).round() as u32;
        if top < h {
            let mut ramp = Vec::with_capacity((p * shadow_h) as usize);
            for y in 0..shadow_h {
                let val = (0.6 * (y as f64 / (shadow_h - 1).max(1) as f64)) as f32;
                for _ in 0..p {
                    ramp.push(val);
                }
            }
            composite_at(
                &mut canvas,
                &rgba_from_alpha([0, 0, 0], &ramp, p, shadow_h),
                f64::from(l),
                f64::from(top) - f64::from(shadow_h),
            );
            let lag = 1.0 - ease_out(clamp01((progress - 0.3) / 0.7));
            let slab = if lag <= 0.0 {
                self.slabs[following].clone()
            } else {
                self.slab(following, lag)
            };
            let vis = crop_rgba(&slab, 0, 0, p, h - top);
            composite_at(&mut canvas, &vis, f64::from(l), f64::from(top));
        }
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, progress) = beat(phase, self.count, 1.45);
        if progress == 0.0 {
            Some(0x0A00_0000 | current as u64)
        } else if progress >= 1.0 - 1e-7 {
            Some(0x0A00_0000 | ((current + 1) % self.count) as u64)
        } else {
            None
        }
    }
}
