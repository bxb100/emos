//! Style 11: `月洞` (MoonGate) — textured museum wall with recessed arched niche and sliding
//! sheets.

use image::GrayImage;
use image::RgbaImage;

use super::apply_grain;
use super::beat;
use super::compute_palettes;
use super::poster_image;
use super::wall_tooth;
use crate::canvas::Canvas2d;
use crate::canvas::rounded_rect_mask;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::multiply_luma;
use crate::gfx::paste_masked;
use crate::gfx::put_alpha;
use crate::gfx::rgba_filled;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::scale_luma;
use crate::gfx::subtract_luma;
use crate::gfx::with_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::ease_in_out;
use crate::text::layout::TextAlign;

const MATTE: f64 = 13.0;
const POSTER_H: f64 = 0.885;
const POSTER_W: f64 = 0.43;
const ARCH: f64 = 0.44;

fn arch_mask(w: u32, h: u32, left: f32, top: f32, bw: f32, bh: f32, ratio: f32) -> GrayImage {
    let mut canvas = Canvas2d::new(w, h);
    canvas.fill_rounded_rect(
        left,
        top,
        bw,
        bh,
        bw * ratio,
        [true, true, false, false],
        [255, 255, 255, 255],
    );
    canvas.into_alpha()
}

pub struct MoonGate {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    sheet_h: f64,
    clip: GrayImage,
    walls: Vec<RgbaImage>,
    sheets: Vec<RgbaImage>,
    lips: Vec<RgbaImage>,
    blocks: Vec<RgbaImage>,
}

impl MoonGate {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let wf = f64::from(w);
        let hf = f64::from(h);
        let palettes = compute_palettes(&ctx);

        let field = wall_tooth((w, h), 11, 0.010, 0.006);
        let mut light = vec![0.0f32; (w * h) as usize];
        let mut floor = vec![0.0f32; (w * h) as usize];
        let mut left_light_raw = vec![0u8; (w * h) as usize];
        let mut right_shade_raw = vec![0u8; (w * h) as usize];

        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        for y in 0..h as usize {
            let yn = y as f64 / hm1;
            let fl = ((yn - 0.62) / 0.38).clamp(0.0, 1.0).powf(1.7) as f32;
            for x in 0..w as usize {
                let xn = x as f64 / wm1;
                let idx = y * w as usize + x;
                light[idx] =
                    (-(((xn - 0.24) / 0.46).powi(2) + ((yn - 0.10) / 0.66).powi(2))).exp() as f32;
                floor[idx] = fl;
                let side = ((xn - 0.18) / 0.30).clamp(0.0, 1.0);
                left_light_raw[idx] = ((0.55 - side) * 255.0).clamp(0.0, 255.0) as u8;
                right_shade_raw[idx] = ((side - 0.45) * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
        let left_light = GrayImage::from_raw(w, h, left_light_raw).expect("left_light size");
        let right_shade = GrayImage::from_raw(w, h, right_shade_raw).expect("right_shade size");

        let mut poster_h = hf * POSTER_H;
        let poster_w = (poster_h * 2.0 / 3.0).min(wf * POSTER_W);
        poster_h = poster_w * 1.5;
        let matte = (MATTE * s).max(2.0);
        let sheet_w = poster_w + matte * 2.0;
        let sheet_h = poster_h + matte * 2.0;
        let sheet_x = wf * 0.042;
        let sheet_y = (hf - sheet_h) * 0.5;
        let thick = (9.0 * s).max(2.0);
        let ox = (sheet_x - thick) as f32;
        let oy = (sheet_y - thick) as f32;
        let ow = (sheet_w + thick * 2.0) as f32;
        let oh = (sheet_h + thick * 2.0) as f32;
        let tf = thick as f32;

        let clip = arch_mask(w, h, ox, oy, ow, oh, ARCH as f32);
        let inner = arch_mask(
            w,
            h,
            ox + tf * 1.6,
            oy + tf * 1.6,
            ow - tf * 3.2,
            oh - tf * 3.2,
            ARCH as f32,
        );
        let outer = arch_mask(
            w,
            h,
            ox - tf,
            oy - tf,
            ow + tf * 2.0,
            oh + tf * 2.0,
            ARCH as f32,
        );
        let lip_shape = subtract_luma(&clip, &inner);
        let rim_shape = subtract_luma(&outer, &clip);

        let text_left = f64::from(ox + ow) + wf * 0.078;
        let text_right = wf - wf * 0.055;

        let mut walls = Vec::with_capacity(count);
        let mut sheets = Vec::with_capacity(count);
        let mut lips = Vec::with_capacity(count);
        let mut blocks = Vec::with_capacity(count);

        for (index, p) in palettes.iter().enumerate() {
            let wc = p.tone(0.245, 0.072, 0.0);
            let mut wall = rgba_filled(w, h, [wc[0], wc[1], wc[2], 255]);
            let light_scaled: Vec<f32> = light.iter().map(|&v| v * 0.26).collect();
            let floor_scaled: Vec<f32> = floor.iter().map(|&v| v * 0.38).collect();
            alpha_composite(
                &mut wall,
                &rgba_from_alpha(p.tone(0.76, 0.045, 0.0), &light_scaled, w, h),
            );
            alpha_composite(&mut wall, &rgba_from_alpha([0, 0, 0], &floor_scaled, w, h));
            apply_grain(&mut wall, &field, 0.028, 0.030);
            let mut seam = Canvas2d::new(w, h);
            let sc = p.tone(0.08, 0.02, 0.0);
            seam.stroke_line(
                (wf * 0.9845) as f32,
                0.0,
                (wf * 0.9845) as f32,
                hf as f32,
                [sc[0], sc[1], sc[2], 46],
                (2.0 * s).round().max(1.0) as f32,
                false,
            );
            alpha_composite(&mut wall, &seam.into_rgba());
            walls.push(wall);

            let mut sheet = Canvas2d::new(w, h);
            let mc = p.tone(0.40, 0.028, 0.0);
            sheet.fill_rect(
                sheet_x as f32,
                sheet_y as f32,
                sheet_w as f32,
                sheet_h as f32,
                [mc[0], mc[1], mc[2], 255],
            );
            let mut sheet_img = sheet.into_rgba();
            let poster = poster_image(&ctx, index, (poster_w as u32, poster_h as u32), mc);
            composite_at(
                &mut sheet_img,
                &poster,
                (sheet_x + matte).floor(),
                (sheet_y + matte).floor(),
            );
            let mut frame_line = Canvas2d::new(w, h);
            let oc = p.tone(0.15, 0.02, 0.0);
            let lw = (1.0 * s).round().max(1.0) as f32;
            frame_line.stroke_rounded_rect(
                (sheet_x + matte) as f32,
                (sheet_y + matte) as f32,
                poster_w as f32,
                poster_h as f32,
                0.0,
                [false; 4],
                [oc[0], oc[1], oc[2], 175],
                lw,
            );
            alpha_composite(&mut sheet_img, &frame_line.into_rgba());
            sheets.push(sheet_img);

            let mut lip = rgba_new(w, h);
            let c_sh = p.tone(0.045, 0.02, 0.0);
            let mut shade_l = rgba_filled(w, h, [c_sh[0], c_sh[1], c_sh[2], 255]);
            put_alpha(
                &mut shade_l,
                &multiply_luma(&lip_shape, &scale_luma(&right_shade, 0.92)),
            );
            alpha_composite(&mut lip, &shade_l);

            let c_hi = p.tone(0.95, 0.012, 0.0);
            let mut shine_l = rgba_filled(w, h, [c_hi[0], c_hi[1], c_hi[2], 255]);
            put_alpha(
                &mut shine_l,
                &multiply_luma(&lip_shape, &scale_luma(&left_light, 0.30)),
            );
            alpha_composite(&mut lip, &shine_l);

            let c_base = p.tone(0.055, 0.02, 0.0);
            let mut base_l = rgba_filled(w, h, [c_base[0], c_base[1], c_base[2], 255]);
            put_alpha(&mut base_l, &scale_luma(&lip_shape, 0.52));
            alpha_composite(&mut lip, &base_l);

            let c_ed = p.tone(0.94, 0.01, 0.0);
            let mut edge_l = rgba_filled(w, h, [c_ed[0], c_ed[1], c_ed[2], 255]);
            put_alpha(&mut edge_l, &scale_luma(&rim_shape, 0.12));
            alpha_composite(&mut lip, &edge_l);
            lips.push(lip);

            blocks.push(Self::label_block(&ctx, p, text_left, text_right));
        }

        let _ = rounded_rect_mask;
        Self {
            w,
            h,
            s,
            count,
            sheet_h,
            clip,
            walls,
            sheets,
            lips,
            blocks,
        }
    }

    fn label_block(
        ctx: &CoverContext,
        palette: &super::Palette,
        left: f64,
        right: f64,
    ) -> RgbaImage {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let wf = f64::from(w);
        let hf = f64::from(h);
        let mf = palette.tone(0.972, 0.012, 0.0);
        let sf = palette.tone(0.815, 0.07, 0.0);
        let (block, margin, ink_h) = ctx.title_block(
            (right - left).max(1.0),
            Some("text"),
            false,
            mf,
            Some(sf),
            None,
            1.0,
            TextAlign::Left,
        );
        let top = hf * 0.5 - ink_h * 0.5 - 6.0 * s;
        let rule_y = top - 46.0 * s;
        let low = top + ink_h + 40.0 * s;

        let mut rules = Canvas2d::new(w, h);
        let c1 = palette.tone(0.70, 0.17, 0.0);
        rules.fill_rect(
            left as f32,
            rule_y as f32,
            (wf * 0.0085) as f32,
            (3.4 * s).max(3.0) as f32,
            [c1[0], c1[1], c1[2], 255],
        );
        let c2 = palette.tone(0.90, 0.02, 0.0);
        rules.fill_rect(
            (left + wf * 0.0215) as f32,
            (rule_y + (1.5 * s).max(1.0)) as f32,
            (right - (left + wf * 0.0215)).max(0.0) as f32,
            (1.1 * s).max(1.0) as f32,
            [c2[0], c2[1], c2[2], 44],
        );
        let c3 = palette.tone(0.88, 0.03, 0.0);
        rules.fill_rect(
            left as f32,
            low as f32,
            ((right - left) * 0.20) as f32,
            (1.8 * s).max(1.4) as f32,
            [c3[0], c3[1], c3[2], 58],
        );
        let c4 = palette.tone(0.90, 0.02, 0.0);
        let low_r_x = left + (right - left) * 0.20 + wf * 0.012;
        rules.fill_rect(
            low_r_x as f32,
            low as f32,
            (right - low_r_x).max(0.0) as f32,
            (1.1 * s).max(1.0) as f32,
            [c4[0], c4[1], c4[2], 22],
        );

        let mut placed = rules.into_rgba();
        composite_at(&mut placed, &block, left - margin, top - margin);
        placed
    }

    fn clip_sheet(&self, layer: &RgbaImage, offset_y: f64) -> RgbaImage {
        let mut moved = rgba_new(self.w, self.h);
        composite_at(&mut moved, layer, 0.0, offset_y);
        let mut clipped = rgba_new(self.w, self.h);
        paste_masked(&mut clipped, &moved, &self.clip, 0, 0);
        clipped
    }
}

impl Cover for MoonGate {
    fn frame(&self, phase: f64) -> RgbaImage {
        let (current, progress) = beat(phase, self.count, 1.75);
        let following = (current + 1) % self.count;
        let blend = ease_in_out(progress);
        let mut canvas = if blend > 0.0 {
            blend_rgba(&self.walls[current], &self.walls[following], blend)
        } else {
            self.walls[current].clone()
        };

        if progress <= 0.0 {
            alpha_composite(&mut canvas, &self.clip_sheet(&self.sheets[current], 0.0));
            alpha_composite(&mut canvas, &self.lips[current]);
            alpha_composite(&mut canvas, &self.blocks[current]);
            return canvas;
        }
        if progress >= 1.0 {
            alpha_composite(&mut canvas, &self.clip_sheet(&self.sheets[following], 0.0));
            alpha_composite(&mut canvas, &self.lips[following]);
            alpha_composite(&mut canvas, &self.blocks[following]);
            return canvas;
        }

        let travel = self.sheet_h + 30.0 * self.s;
        let glide = ease_in_out(progress);
        alpha_composite(
            &mut canvas,
            &self.clip_sheet(&self.sheets[current], -travel * glide),
        );
        alpha_composite(
            &mut canvas,
            &self.clip_sheet(&self.sheets[following], travel * (1.0 - glide)),
        );
        alpha_composite(&mut canvas, &self.lips[current]);
        alpha_composite(
            &mut canvas,
            &with_alpha(&self.blocks[current], (1.0 - progress * 2.8).max(0.0)),
        );
        alpha_composite(
            &mut canvas,
            &with_alpha(&self.blocks[following], (progress * 2.8 - 1.8).max(0.0)),
        );
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let (current, progress) = beat(phase, self.count, 1.75);
        if progress <= 0.0 {
            Some(0x0B00_0000 | current as u64)
        } else if progress >= 1.0 {
            Some(0x0B00_0000 | ((current + 1) % self.count) as u64)
        } else {
            None
        }
    }
}
