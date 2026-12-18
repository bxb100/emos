//! Style 13: `焦距` (Aperture) — mirrorless EVF viewfinder with twin titanium shutter curtains.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Mutex;

use image::RgbaImage;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;

use super::lerp;
use crate::canvas::Canvas2d;
use crate::filter::adjust_contrast;
use crate::filter::gaussian_blur_luma;
use crate::filter::gaussian_blur_rgba;
use crate::gfx::alpha_composite;
use crate::gfx::blend_rgba;
use crate::gfx::composite_at;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::gfx::with_alpha;
use crate::styles::Cover;
use crate::styles::CoverContext;
use crate::styles::GHOST_WHITE;
use crate::styles::SILVER;
use crate::styles::clamp01;
use crate::styles::ease_out;
use crate::styles::smooth;
use crate::text::draw_text_rgba;
use crate::text::layout::TextAlign;
use crate::text::text_vertical_ink;
use crate::text::tracked_width;
use crate::warp::Resample;
use crate::warp::crop_resize_rgba;
use crate::warp::resize_rgba;

const META_SPECS: [(&str, &str, &str); 6] = [
    ("24mm", "f/1.4", "1/500"),
    ("35mm", "f/1.4", "1/250"),
    ("50mm", "f/1.2", "1/1000"),
    ("85mm", "f/1.4", "1/500"),
    ("105mm", "f/2.0", "1/250"),
    ("135mm", "f/1.8", "1/640"),
];

const CLOSE_FRAMES: f64 = 2.0;
const LOCK_FRAMES: f64 = 1.0;
const OPEN_FRAMES: f64 = 2.0;

pub struct Aperture {
    w: u32,
    h: u32,
    s: f64,
    count: usize,
    accent: [u8; 3],
    frames: Vec<RgbaImage>,
    soft_blur: Vec<RgbaImage>,
    cx_f: f64,
    cy_f: f64,
    scrim: RgbaImage,
    curtain_metal: Vec<[f32; 3]>,
    pad_x: f64,
    pad_y: f64,
    arm: f64,
    hud: RgbaImage,
    counters: Vec<RgbaImage>,
    af_lit: RgbaImage,
    scale_x: f64,
    scale_top: f64,
    scale_bot: f64,
    rest_cache: Mutex<HashMap<usize, RgbaImage>>,
    curtain_cache: Mutex<HashMap<(i32, i32), RgbaImage>>,
}

impl Aperture {
    pub fn new(ctx: CoverContext) -> Self {
        let w = ctx.w;
        let h = ctx.h;
        let s = ctx.s;
        let count = ctx.count;
        let accent = ctx.accent_rgb();
        let wf = f64::from(w);
        let hf = f64::from(h);

        let frames: Vec<RgbaImage> = (0..count)
            .map(|i| adjust_contrast(&ctx.fit(i, (w, h), 0.5, true), 1.07))
            .collect();
        let blur_r = (5.2 * s).max(1.2) as f32;
        let soft_blur: Vec<RgbaImage> = frames
            .iter()
            .map(|im| gaussian_blur_rgba(im, blur_r))
            .collect();

        let cx_f = 0.50;
        let cy_f = 0.485;
        let wm1 = (w.saturating_sub(1)).max(1) as f64;
        let hm1 = (h.saturating_sub(1)).max(1) as f64;
        let strength = ctx.scrim_strength();
        let mut scrim_alpha = vec![0.0f32; (w * h) as usize];
        let mut curtain_metal = vec![[0.0f32; 3]; (w * h) as usize];

        let mut rng = SmallRng::seed_from_u64(1319);
        let sample_norm = |rng: &mut SmallRng| -> f32 {
            let u1 = rng.random::<f32>().max(1e-6);
            let u2 = rng.random::<f32>();
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos()
        };

        for y in 0..h as usize {
            let yn = y as f64 / hm1;
            let top_band = smooth((0.15 - yn) / 0.15) * 0.36;
            let bot_band = smooth((yn - 0.85) / 0.15) * 0.34;
            let row_noise = sample_norm(&mut rng);
            let vert_grad = 1.0 - 0.16 * (yn as f32 - 0.5).abs();
            for x in 0..w as usize {
                let xn = x as f64 / wm1;
                let radial = (((xn - 0.50) / 0.62).powi(2) + ((yn - 0.48) / 0.62).powi(2)).sqrt();
                let vignette = smooth((radial - 0.54) / 0.62) * 0.54;
                let bot_left = smooth((0.55 - xn) / 0.55) * smooth((yn - 0.36) / 0.64) * 0.84;
                let a = (1.0
                    - (1.0 - vignette) * (1.0 - bot_left) * (1.0 - top_band) * (1.0 - bot_band))
                    * strength;
                let idx = y * w as usize + x;
                scrim_alpha[idx] = a.clamp(0.0, 1.0) as f32;

                let fine_noise = sample_norm(&mut rng) * 0.42;
                let hor_sheen = 15.0 + 14.0 * (-(((xn as f32 - 0.42) / 0.42).powi(2))).exp();
                let metal = hor_sheen * vert_grad + row_noise * 1.25 + fine_noise * 0.55;
                curtain_metal[idx] = [metal * 0.94, metal * 0.99, metal * 1.10];
            }
        }
        let scrim = rgba_from_alpha([5, 6, 9], &scrim_alpha, w, h);

        let pad_x = wf * 0.044;
        let pad_y = hf * 0.070;
        let arm = hf * 0.056;
        let mut hud =
            Self::render_corners_layer(w, h, s, pad_x, pad_y, arm, [248, 250, 255, 212], true, 1.0);

        // EV scale
        let mut ev = Canvas2d::new(w * 2, h * 2);
        let ev_y = (pad_y + 22.0 * s) * 2.0;
        let ev_cx = wf;
        let ev_span = wf * 0.13 * 2.0;
        let sh_d = (1.3 * s * 2.0).round().max(1.0);
        for k in -6i32..=6 {
            let tx = ev_cx + (f64::from(k) / 6.0) * (ev_span * 0.5);
            let major = k % 3 == 0;
            let th = (if major { 10.5 } else { 6.0 }) * s * 2.0;
            let a = if major { 198 } else { 118 };
            let w_ev = ((if k == 0 { 3.2 } else { 2.2 }) * s).round().max(2.0) as f32;
            ev.stroke_line(
                (tx + sh_d) as f32,
                (ev_y - th * 0.6 + sh_d) as f32,
                (tx + sh_d) as f32,
                (ev_y + th * 0.6 + sh_d) as f32,
                [0, 0, 0, 120],
                w_ev,
                false,
            );
            let (col, mul) = if k == 0 {
                ([accent[0], accent[1], accent[2], 248], 0.72)
            } else {
                ([246, 249, 255, a], 0.52)
            };
            ev.stroke_line(
                tx as f32,
                (ev_y - th * mul) as f32,
                tx as f32,
                (ev_y + th * mul) as f32,
                col,
                w_ev,
                false,
            );
        }
        let ev_down = resize_rgba(&ev.into_rgba(), w, h, Resample::Lanczos);
        alpha_composite(&mut hud, &ev_down);

        let tshadow = ctx.text_shadow(170);
        let (block, margin, ink_h) = ctx.title_block(
            wf * 0.54,
            Some("text"),
            false,
            GHOST_WHITE,
            Some(SILVER),
            Some(tshadow),
            1.0,
            TextAlign::Left,
        );
        composite_at(
            &mut hud,
            &block,
            pad_x + 34.0 * s - margin,
            hf - pad_y - 34.0 * s - ink_h - margin + ctx.title_offset_y(),
        );

        let num_sz = (36.0 * s).round().max(10.0) as f32;
        let tot_sz = (27.0 * s).round().max(9.0) as f32;
        let meta_sz = (27.0 * s).round().max(9.0) as f32;
        let tag_sz = (24.0 * s).round().max(8.0) as f32;

        let cx0 = pad_x + 28.0 * s;
        let cy0 = pad_y + 22.0 * s;
        let dot_r = (5.5 * s).round().max(2.5) as f32;
        let rx_meta = wf - pad_x - 24.0 * s;
        let ry_bot = hf - pad_y - 22.0 * s;

        let (_, num_bot) = text_vertical_ink(ctx.sub_font(), num_sz, "0");
        let (num_top, _) = text_vertical_ink(ctx.sub_font(), num_sz, "0");
        let num_mid = -(num_top + num_bot) * 0.5;
        let (tot_top, tot_bot) = text_vertical_ink(ctx.sub_font(), tot_sz, "0");
        let tot_mid = -(tot_top + tot_bot) * 0.5;
        let (meta_top, meta_bot) = text_vertical_ink(ctx.sub_font(), meta_sz, "0");
        let meta_mid = -(meta_top + meta_bot) * 0.5;
        let (tag_top, tag_bot) = text_vertical_ink(ctx.sub_font(), tag_sz, "AF");
        let tag_mid = -(tag_top + tag_bot) * 0.5;

        let mut counters = Vec::with_capacity(count);
        for idx in 0..count {
            let mut dots = Canvas2d::new(w, h);
            dots.fill_ellipse(
                cx0 as f32,
                cy0 as f32,
                dot_r * 1.9,
                dot_r * 1.9,
                [accent[0], accent[1], accent[2], 56],
            );
            dots.fill_ellipse(
                cx0 as f32,
                cy0 as f32,
                dot_r,
                dot_r,
                [accent[0], accent[1], accent[2], 250],
            );
            let mut c_layer = dots.into_rgba();

            let txt_x = (cx0 + f64::from(dot_r) + 14.0 * s) as f32;
            let cur_s = format!("{:02}", idx + 1);
            let by_num = cy0 as f32 + num_mid;
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                num_sz,
                &cur_s,
                txt_x + 1.0,
                by_num + 2.0,
                0.0,
                [0, 0, 0, 150],
            );
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                num_sz,
                &cur_s,
                txt_x,
                by_num + 1.0,
                0.0,
                [GHOST_WHITE[0], GHOST_WHITE[1], GHOST_WHITE[2], 248],
            );
            let nw = tracked_width(ctx.sub_font(), num_sz, &cur_s, 0.0);
            let tot_s = format!(" / {count:02}");
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                tot_sz,
                &tot_s,
                txt_x + nw + (2.0 * s) as f32,
                cy0 as f32 + tot_mid + 2.0,
                0.0,
                [SILVER[0], SILVER[1], SILVER[2], 195],
            );

            let (focal, ap, spd) = META_SPECS[idx % META_SPECS.len()];
            let meta_txt = format!("{focal}  {ap}  {spd}");
            let mw = tracked_width(ctx.sub_font(), meta_sz, &meta_txt, 0.0);
            let mx = rx_meta as f32 - mw;
            let by_meta = cy0 as f32 + meta_mid;
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                meta_sz,
                &meta_txt,
                mx + 1.0,
                by_meta + 2.0,
                0.0,
                [0, 0, 0, 150],
            );
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                meta_sz,
                &meta_txt,
                mx,
                by_meta + 1.0,
                0.0,
                [238, 242, 248, 212],
            );

            let af_w = tracked_width(ctx.sub_font(), tag_sz, "AF-S", 0.0);
            let ax = rx_meta as f32 - af_w;
            let by_tag = ry_bot as f32 + tag_mid;
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                tag_sz,
                "AF-S",
                ax + 1.0,
                by_tag + 1.0,
                0.0,
                [0, 0, 0, 140],
            );
            draw_text_rgba(
                &mut c_layer,
                ctx.sub_font(),
                tag_sz,
                "AF-S",
                ax,
                by_tag,
                0.0,
                [215, 222, 232, 138],
            );
            counters.push(c_layer);
        }

        let mut af_lit = rgba_new(w, h);
        let af_w = tracked_width(ctx.sub_font(), tag_sz, "AF-S", 0.0);
        draw_text_rgba(
            &mut af_lit,
            ctx.sub_font(),
            tag_sz,
            "AF-S",
            rx_meta as f32 - af_w,
            ry_bot as f32 + tag_mid,
            0.0,
            [accent[0], accent[1], accent[2], 255],
        );

        Self {
            w,
            h,
            s,
            count,
            accent,
            frames,
            soft_blur,
            cx_f,
            cy_f,
            scrim,
            curtain_metal,
            pad_x,
            pad_y,
            arm,
            hud,
            counters,
            af_lit,
            scale_x: wf - pad_x - 20.0 * s,
            scale_top: hf * 0.30,
            scale_bot: hf * 0.70,
            rest_cache: Mutex::new(HashMap::new()),
            curtain_cache: Mutex::new(HashMap::new()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_corners_layer(
        w: u32,
        h: u32,
        s: f64,
        pad_x: f64,
        pad_y: f64,
        arm: f64,
        col: [u8; 4],
        shadow: bool,
        lw_mult: f64,
    ) -> RgbaImage {
        let ss = 2.0;
        let mut c = Canvas2d::new(w * 2, h * 2);
        let px = pad_x * ss;
        let py = pad_y * ss;
        let a = arm * ss;
        let lw = (2.5 * s * lw_mult * ss).round().max(2.0) as f32;
        let w2 = f64::from(w) * ss;
        let h2 = f64::from(h) * ss;
        let corners = [
            (px, py, 1.0, 1.0),
            (w2 - px, py, -1.0, 1.0),
            (px, h2 - py, 1.0, -1.0),
            (w2 - px, h2 - py, -1.0, -1.0),
        ];
        if shadow {
            let off = (1.5 * s * ss).round().max(2.0);
            for &(sx, sy, dx, dy) in &corners {
                c.stroke_line(
                    (sx + off) as f32,
                    (sy + off) as f32,
                    (sx + dx * a + off) as f32,
                    (sy + off) as f32,
                    [0, 0, 0, 118],
                    lw,
                    false,
                );
                c.stroke_line(
                    (sx + off) as f32,
                    (sy + off) as f32,
                    (sx + off) as f32,
                    (sy + dy * a + off) as f32,
                    [0, 0, 0, 118],
                    lw,
                    false,
                );
            }
        }
        for &(sx, sy, dx, dy) in &corners {
            c.stroke_line(
                sx as f32,
                sy as f32,
                (sx + dx * a) as f32,
                sy as f32,
                col,
                lw,
                false,
            );
            c.stroke_line(
                sx as f32,
                sy as f32,
                sx as f32,
                (sy + dy * a) as f32,
                col,
                lw,
                false,
            );
        }
        resize_rgba(&c.into_rgba(), w, h, Resample::Lanczos)
    }

    fn draw_reticle(
        &self,
        canvas: &mut RgbaImage,
        box_scale: f64,
        lock_glow: f64,
        flash_white: f64,
    ) {
        let ss = 2.0;
        let wf = f64::from(self.w) * ss;
        let hf = f64::from(self.h) * ss;
        let cx = wf * self.cx_f;
        let cy = hf * self.cy_f;
        let bw = hf * 0.168 * box_scale / 1.0 * 1.0;
        let bh = hf * 0.120 * box_scale;
        let arm = hf * 0.036 * (0.86 + 0.14 * box_scale);
        let cross = hf * 0.0155;
        let gap = (5.2 * self.s * ss).max(3.5);

        let (col, glow_col) = if flash_white > 0.05 {
            (
                [
                    255,
                    255,
                    255,
                    (205.0 + 50.0 * flash_white).round().min(255.0) as u8,
                ],
                Some([255, 255, 255, (100.0 * flash_white).round() as u8]),
            )
        } else if lock_glow > 0.02 {
            (
                [
                    lerp(248.0, f64::from(self.accent[0]), lock_glow).round() as u8,
                    lerp(248.0, f64::from(self.accent[1]), lock_glow).round() as u8,
                    lerp(248.0, f64::from(self.accent[2]), lock_glow).round() as u8,
                    (165.0 + 90.0 * lock_glow).round() as u8,
                ],
                Some([
                    self.accent[0],
                    self.accent[1],
                    self.accent[2],
                    (92.0 * lock_glow).round() as u8,
                ]),
            )
        } else {
            ([250, 252, 255, 196], None)
        };

        let x0 = cx - bw;
        let x1 = cx + bw;
        let y0 = cy - bh;
        let y1 = cy + bh;
        let lw = ((2.05 + 0.95 * lock_glow.max(flash_white)) * self.s * ss)
            .round()
            .max(2.0) as f32;
        let cw = (1.65 * self.s * ss).round().max(2.0) as f32;
        let corners = [
            (x0, y0, 1.0, 1.0),
            (x1, y0, -1.0, 1.0),
            (x0, y1, 1.0, -1.0),
            (x1, y1, -1.0, -1.0),
        ];
        let ret_lines = [
            (cx - cross - gap, cy, cx - gap, cy),
            (cx + gap, cy, cx + cross + gap, cy),
            (cx, cy - cross - gap, cx, cy - gap),
            (cx, cy + gap, cx, cy + cross + gap),
        ];

        let mut halo_c = Canvas2d::new(self.w * 2, self.h * 2);
        let h_lw = lw + (2.8 * self.s * ss).round().max(2.0) as f32;
        let h_cw = cw + (2.4 * self.s * ss).round().max(2.0) as f32;
        for &(sx, sy, dx, dy) in &corners {
            halo_c.stroke_line(
                sx as f32,
                sy as f32,
                (sx + dx * arm) as f32,
                sy as f32,
                [0, 0, 0, 108],
                h_lw,
                false,
            );
            halo_c.stroke_line(
                sx as f32,
                sy as f32,
                sx as f32,
                (sy + dy * arm) as f32,
                [0, 0, 0, 108],
                h_lw,
                false,
            );
        }
        for &(ax, ay, bx, by) in &ret_lines {
            halo_c.stroke_line(
                ax as f32,
                ay as f32,
                bx as f32,
                by as f32,
                [0, 0, 0, 108],
                h_cw,
                false,
            );
        }
        let mut halo = gaussian_blur_rgba(&halo_c.into_rgba(), (2.8 * self.s * ss).max(1.8) as f32);

        if let Some(gc) = glow_col {
            let mut gl_c = Canvas2d::new(self.w * 2, self.h * 2);
            let glw = (6.0 * self.s * ss).round().max(4.0) as f32;
            for &(sx, sy, dx, dy) in &corners {
                gl_c.stroke_line(
                    sx as f32,
                    sy as f32,
                    (sx + dx * arm) as f32,
                    sy as f32,
                    gc,
                    glw,
                    false,
                );
                gl_c.stroke_line(
                    sx as f32,
                    sy as f32,
                    sx as f32,
                    (sy + dy * arm) as f32,
                    gc,
                    glw,
                    false,
                );
            }
            let gl = gaussian_blur_rgba(&gl_c.into_rgba(), (2.4 * self.s * ss).max(1.5) as f32);
            alpha_composite(&mut halo, &gl);
        }

        let mut fg = Canvas2d::new(self.w * 2, self.h * 2);
        for &(sx, sy, dx, dy) in &corners {
            fg.stroke_line(
                sx as f32,
                sy as f32,
                (sx + dx * arm) as f32,
                sy as f32,
                col,
                lw,
                false,
            );
            fg.stroke_line(
                sx as f32,
                sy as f32,
                sx as f32,
                (sy + dy * arm) as f32,
                col,
                lw,
                false,
            );
        }
        for &(ax, ay, bx, by) in &ret_lines {
            fg.stroke_line(ax as f32, ay as f32, bx as f32, by as f32, col, cw, false);
        }
        if lock_glow > 0.35 {
            let dr = (2.6 * self.s * ss).max(2.0) as f32;
            fg.fill_ellipse(
                cx as f32,
                cy as f32,
                dr,
                dr,
                [
                    self.accent[0],
                    self.accent[1],
                    self.accent[2],
                    (245.0 * lock_glow).round() as u8,
                ],
            );
        }
        alpha_composite(&mut halo, &fg.into_rgba());
        let down = resize_rgba(&halo, self.w, self.h, Resample::Lanczos);
        alpha_composite(canvas, &down);
    }

    fn curtain_overlay(&self, close_amount: f64, speed_blur: f64) -> RgbaImage {
        let key = (
            (close_amount * 1000.0).round() as i32,
            (speed_blur * 100.0).round() as i32,
        );
        if let Ok(guard) = self.curtain_cache.lock()
            && let Some(hit) = guard.get(&key)
        {
            return hit.clone();
        }

        let w = self.w;
        let h = self.h;
        let s = self.s;
        let cy_px = f64::from(h) * self.cy_f;
        let top_edge = lerp(-6.0 * s, cy_px, close_amount);
        let bot_edge = lerp(f64::from(h) + 6.0 * s, cy_px, close_amount);
        let feather = ((1.8 + 6.4 * speed_blur) * s).max(1.1);
        let panel_step = f64::from(h) * 0.165;
        let full_closed = close_amount >= 0.995;
        let lip_w = (2.3 * s).max(1.1);
        let sh_w = (14.0 * s).max(4.0);

        let mut out = rgba_new(w, h);
        let raw = out.as_mut();
        for y in 0..h as usize {
            let yp = y as f64;
            let top_cov = smooth((top_edge - yp) / feather);
            let bot_cov = smooth((yp - bot_edge) / feather);
            let curtain_a = if full_closed {
                1.0
            } else {
                top_cov.max(bot_cov).clamp(0.0, 1.0)
            };

            let d_top = (top_edge - yp).max(0.0);
            let d_bot = (yp - bot_edge).max(0.0);
            let rel_d = if (full_closed && yp <= cy_px) || (!full_closed && top_cov >= bot_cov) {
                d_top
            } else {
                d_bot
            };

            let mod_p = rel_d % panel_step;
            let valid_rib = smooth((rel_d - 5.0 * s) / (5.0 * s));
            let seam_shadow = (-((mod_p / (4.2 * s).max(1.8)).powf(1.4))).exp() * 0.42 * valid_rib;
            let seam_glint =
                (-(((mod_p - 1.3 * s) / (1.5 * s).max(0.8)).powi(2))).exp() * 16.0 * valid_rib;

            let (lip_term, center_gap, lip_hit, drop_a) = if !full_closed {
                let l = (-(((yp - (top_edge - 1.3 * s)) / lip_w).powi(2)))
                    .exp()
                    .max((-(((yp - (bot_edge + 1.3 * s)) / lip_w).powi(2))).exp());
                let st = if yp > top_edge {
                    (-(((yp - top_edge).max(0.0) / sh_w).powf(1.2))).exp()
                } else {
                    0.0
                };
                let sb = if yp < bot_edge {
                    (-(((bot_edge - yp).max(0.0) / sh_w).powf(1.2))).exp()
                } else {
                    0.0
                };
                (l * 0.85, 0.0, 0.0, st.max(sb) * 0.60 * (1.0 - curtain_a))
            } else {
                let cg = (-(((yp - cy_px) / (2.0 * s).max(1.0)).powi(2))).exp();
                let lh = (-(((yp - (cy_px - 3.2 * s)) / (1.8 * s).max(1.0)).powi(2)))
                    .exp()
                    .max((-(((yp - (cy_px + 3.2 * s)) / (1.8 * s).max(1.0)).powi(2))).exp());
                (0.0, cg * 0.88, lh * 0.62, 0.0)
            };

            let total_a = if full_closed {
                1.0
            } else {
                (curtain_a + drop_a).clamp(0.0, 1.0)
            };
            let cover_mul = if full_closed {
                1.0
            } else {
                curtain_a / total_a.max(1e-4)
            };

            for x in 0..w as usize {
                let idx = y * w as usize + x;
                let xn = x as f64 / (w.saturating_sub(1)).max(1) as f64;
                let mid_focus = 0.48 + 0.52 * (-(((xn - 0.50) / 0.44).powi(2))).exp();
                let m = self.curtain_metal[idx];
                let mut r = f64::from(m[0]) * (1.0 - seam_shadow) + seam_glint;
                let mut g = f64::from(m[1]) * (1.0 - seam_shadow) + seam_glint;
                let mut b = f64::from(m[2]) * (1.0 - seam_shadow) + seam_glint;

                if !full_closed {
                    let add = lip_term * mid_focus;
                    r += 186.0 * add;
                    g += 212.0 * add;
                    b += 224.0 * add;
                } else {
                    let add = lip_hit * mid_focus;
                    r = r * (1.0 - center_gap) + 186.0 * add;
                    g = g * (1.0 - center_gap) + 212.0 * add;
                    b = b * (1.0 - center_gap) + 224.0 * add;
                }
                let d4 = idx * 4;
                raw[d4] = (r * cover_mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 1] = (g * cover_mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 2] = (b * cover_mul).clamp(0.0, 255.0) as u8;
                raw[d4 + 3] = (total_a * 255.0).clamp(0.0, 255.0) as u8;
            }
        }

        if let Ok(mut guard) = self.curtain_cache.lock()
            && guard.len() < 64
        {
            guard.insert(key, out.clone());
        }
        out
    }

    fn apply_exposure_flash(img: RgbaImage, strength: f64) -> RgbaImage {
        if strength <= 0.01 {
            return img;
        }
        let mut out = img;
        let lift = 1.0 + strength * 1.28;
        let blend = strength * 0.50;
        let white = [255.0, 253.0, 248.0];
        for p in out.pixels_mut() {
            for c in 0..3 {
                let lifted = f64::from(p.0[c]) * lift;
                let res = lifted + (white[c] - lifted.min(255.0)) * blend;
                p.0[c] = res.clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    fn shift_image(img: &RgbaImage, dy_px: f64) -> RgbaImage {
        if dy_px.abs() < 0.4 {
            return img.clone();
        }
        let w = f64::from(img.width());
        let h = f64::from(img.height());
        let pad = dy_px.abs().round().max(1.0);
        let zoom = 1.0 + (pad * 2.2) / h;
        let cw = w / zoom;
        let ch = h / zoom;
        let left = (w - cw) * 0.5;
        let top = ((h - ch) * 0.5 - dy_px).clamp(0.0, h - ch);
        crop_resize_rgba(
            img,
            (left, top, left + cw, top + ch),
            img.width(),
            img.height(),
            Resample::Bilinear,
        )
    }

    fn draw_scale(&self, canvas: &mut RgbaImage, step_p: f64) {
        let mut sc = Canvas2d::new(self.w, self.h);
        let sx = self.scale_x as f32;
        let ticks = (self.count * 2 - 1).max(7);
        let lw = (2.0 * self.s).round().max(1.0) as f32;
        for k in 0..ticks {
            let ty = lerp(
                self.scale_top,
                self.scale_bot,
                k as f64 / (ticks - 1).max(1) as f64,
            ) as f32;
            let major = k % 2 == 0;
            let tw = (if major { 19.0 } else { 9.5 } * self.s) as f32;
            sc.stroke_line(
                sx - tw,
                ty,
                sx,
                ty,
                [248, 250, 255, if major { 162 } else { 90 }],
                lw,
                false,
            );
        }
        let dot_y = if self.count > 1 {
            lerp(
                self.scale_top,
                self.scale_bot,
                step_p.rem_euclid(self.count as f64) / (self.count - 1) as f64,
            )
        } else {
            self.scale_top
        } as f32;
        let r = (5.2 * self.s).round().max(2.8) as f32;
        let dx = sx - (29.0 * self.s) as f32;
        sc.fill_ellipse(
            dx,
            dot_y,
            r * 1.9,
            r * 1.9,
            [self.accent[0], self.accent[1], self.accent[2], 62],
        );
        sc.fill_ellipse(
            dx,
            dot_y,
            r,
            r,
            [self.accent[0], self.accent[1], self.accent[2], 255],
        );
        alpha_composite(canvas, &sc.into_rgba());
    }
}

impl Cover for Aperture {
    fn frame(&self, phase: f64) -> RgbaImage {
        let beat_pos = phase.rem_euclid(1.0) * self.count as f64;
        let current = (beat_pos.floor() as usize) % self.count;
        let following = (current + 1) % self.count;
        let u = beat_pos - beat_pos.floor();

        let beat_f = 45.0;
        let af_f = 4.0;
        let settle_f = 5.0;
        let trans_f = af_f + CLOSE_FRAMES + LOCK_FRAMES + OPEN_FRAMES + settle_f;
        let hold_f = (beat_f - trans_f).max(8.0);
        let f = u * beat_f;

        if f < hold_f || self.count <= 1 {
            if let Ok(guard) = self.rest_cache.lock()
                && let Some(hit) = guard.get(&current)
            {
                return hit.clone();
            }
            let mut canvas = self.frames[current].clone();
            alpha_composite(&mut canvas, &self.scrim);
            alpha_composite(&mut canvas, &self.hud);
            alpha_composite(&mut canvas, &self.counters[current]);
            self.draw_reticle(&mut canvas, 1.0, 0.0, 0.0);
            self.draw_scale(&mut canvas, current as f64);
            if let Ok(mut guard) = self.rest_cache.lock() {
                guard.insert(current, canvas.clone());
            }
            return canvas;
        }

        let s = self.s;
        let t_f = f - hold_f;
        let mut close = 0.0;
        let mut speed_blur = 0.0;
        let mut flash = 0.0;
        let mut shake_y = 0.0;
        let mut lock_glow = 0.0;
        let mut flash_white_hud = 0.0;
        let mut box_scale = 1.0;
        let mut scale_pos = current as f64;
        let mut counter = &self.counters[current];
        let mut blackout = false;

        let mut img = if t_f < af_f {
            let p = t_f / af_f;
            if p < 0.45 {
                let q = p / 0.45;
                box_scale = lerp(1.07, 0.82, ease_out(q));
                lock_glow = 0.40 * q;
                let blended = blend_rgba(
                    &self.frames[current],
                    &self.soft_blur[current],
                    0.50 * (q * PI).sin(),
                );
                crate::warp::slid(&blended, 1.0 + 0.020 * ease_out(q), 0.0, 0.0)
            } else {
                let q = (p - 0.45) / 0.55;
                box_scale = 0.82 - 0.022 * (q * PI).sin();
                lock_glow = 1.0;
                crate::warp::slid(&self.frames[current], 1.020, 0.0, 0.0)
            }
        } else if t_f < af_f + CLOSE_FRAMES {
            let p = (t_f - af_f + 0.5) / CLOSE_FRAMES;
            let p_c = p.clamp(0.15, 0.94);
            close = p_c.powf(1.15);
            speed_blur = 0.72 + 0.28 * p_c;
            flash = 0.54 * (1.0 - p_c * 1.4).max(0.0);
            shake_y = 6.0 * s * (p_c * PI).sin();
            box_scale = 0.80;
            flash_white_hud = (1.0 - p_c * 1.3).max(0.0);
            scale_pos = lerp(current as f64, current as f64 + 0.45, p_c);
            crate::warp::slid(&self.frames[current], lerp(1.020, 1.028, p_c), 0.0, 0.0)
        } else if t_f < af_f + CLOSE_FRAMES + LOCK_FRAMES {
            close = 1.0;
            blackout = true;
            counter = &self.counters[following];
            scale_pos = current as f64 + 0.55;
            self.frames[following].clone()
        } else if t_f < af_f + CLOSE_FRAMES + LOCK_FRAMES + OPEN_FRAMES {
            let p = (t_f - af_f - CLOSE_FRAMES - LOCK_FRAMES + 0.5) / OPEN_FRAMES;
            let p_o = p.clamp(0.08, 0.92);
            let e = 1.0 - (1.0 - p_o).powf(1.25);
            close = 1.0 - e;
            speed_blur = (1.0 - p_o) * 0.92;
            flash = 0.68 * (1.0 - p_o).powf(1.2);
            shake_y = -4.8 * s * (p_o * PI).sin();
            counter = &self.counters[following];
            box_scale = lerp(0.84, 1.02, e);
            flash_white_hud = (0.88 * (1.0 - p_o * 1.3)).max(0.0);
            scale_pos = lerp(current as f64 + 0.55, (current + 1) as f64, e);
            let blended = blend_rgba(
                &self.soft_blur[following],
                &self.frames[following],
                clamp01(0.50 + 0.50 * e),
            );
            crate::warp::slid(&blended, lerp(1.034, 1.008, e), 0.0, 0.0)
        } else {
            let p = clamp01((t_f - af_f - CLOSE_FRAMES - LOCK_FRAMES - OPEN_FRAMES) / settle_f);
            let ep = ease_out(p);
            flash = 0.14 * (1.0 - ep).powi(2);
            counter = &self.counters[following];
            box_scale = lerp(1.02, 1.0, ep);
            lock_glow = if (0.15..=0.70).contains(&p) {
                (((p - 0.15) / 0.55) * PI).sin() * 0.50
            } else {
                0.0
            };
            scale_pos = (current + 1) as f64;
            let z = (lerp(1.008, 1.0, ep) - (p * PI).sin() * (1.0 - p) * 0.006).max(1.0);
            crate::warp::slid(&self.frames[following], z, 0.0, 0.0)
        };

        if !blackout {
            img = Self::shift_image(&img, shake_y);
            img = Self::apply_exposure_flash(img, flash);
        }

        let mut canvas = img;
        if !blackout {
            alpha_composite(&mut canvas, &self.scrim);
        }
        if close > 0.005 {
            alpha_composite(&mut canvas, &self.curtain_overlay(close, speed_blur));
        }

        alpha_composite(&mut canvas, &self.hud);
        if blackout {
            alpha_composite(&mut canvas, &with_alpha(counter, 0.52));
        } else {
            alpha_composite(&mut canvas, counter);
            if flash_white_hud > 0.05 {
                let c_layer = Self::render_corners_layer(
                    self.w,
                    self.h,
                    s,
                    self.pad_x,
                    self.pad_y,
                    self.arm,
                    [255, 255, 255, (238.0 * flash_white_hud).round() as u8],
                    false,
                    1.42,
                );
                alpha_composite(&mut canvas, &c_layer);
                let mut border = Canvas2d::new(self.w, self.h);
                let bw = (3.8 * s).round().max(2.0) as f32;
                border.stroke_rounded_rect(
                    0.0,
                    0.0,
                    (self.w - 1) as f32,
                    (self.h - 1) as f32,
                    0.0,
                    [false; 4],
                    [255, 255, 255, (148.0 * flash_white_hud).round() as u8],
                    bw,
                );
                alpha_composite(&mut canvas, &border.into_rgba());
            } else if lock_glow > 0.04 {
                let c_layer = Self::render_corners_layer(
                    self.w,
                    self.h,
                    s,
                    self.pad_x,
                    self.pad_y,
                    self.arm,
                    [
                        self.accent[0],
                        self.accent[1],
                        self.accent[2],
                        (220.0 * lock_glow).round() as u8,
                    ],
                    false,
                    1.20,
                );
                alpha_composite(&mut canvas, &c_layer);
                alpha_composite(&mut canvas, &with_alpha(&self.af_lit, lock_glow));
            }
            self.draw_reticle(&mut canvas, box_scale, lock_glow, flash_white_hud);
            self.draw_scale(&mut canvas, scale_pos);
        }

        let _ = gaussian_blur_luma;
        canvas
    }

    fn state_key(&self, phase: f64) -> Option<u64> {
        let beat_pos = phase.rem_euclid(1.0) * self.count as f64;
        let current = (beat_pos.floor() as usize) % self.count;
        let u = beat_pos - beat_pos.floor();
        let beat_f = 45.0;
        let trans_f = 4.0 + CLOSE_FRAMES + LOCK_FRAMES + OPEN_FRAMES + 5.0;
        let hold_f = (beat_f - trans_f).max(8.0);
        if u * beat_f < hold_f || self.count <= 1 {
            Some(0x0D00_0000 | current as u64)
        } else {
            None
        }
    }
}
