//! Cover trait, shared base context (`CoverContext`), timeline helpers, and style factory.

pub mod classic;
pub mod extra;
pub mod poster;

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Mutex;

use anyhow::Result;
use anyhow::bail;
use image::GrayImage;
use image::RgbaImage;

use crate::canvas::border_layer;
use crate::canvas::play_chip;
use crate::canvas::rounded_mask;
use crate::catalog::MINT;
use crate::catalog::TypeSpec;
use crate::color::mix;
use crate::filter::adjust_brightness;
use crate::filter::gaussian_blur_rgba;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::paste_solid_masked;
use crate::gfx::rgba_from_alpha;
use crate::gfx::rgba_new;
use crate::text::FontData;
use crate::text::layout::TextAlign;
use crate::text::layout::TextShadow;
use crate::text::layout::TitleLayout;
use crate::text::layout::TitlePart;
use crate::text::layout::VerticalBlock;
use crate::vision::Picture;

pub const GHOST_WHITE: [u8; 3] = [248, 248, 255];
pub const SILVER: [u8; 3] = [198, 203, 210];
pub const INK: [u8; 3] = [15, 15, 17];
pub const CARD: [u8; 3] = [27, 27, 29];

/// Rendered cover design capable of producing any frame at `phase in [0, 1)`.
pub trait Cover: Send + Sync {
    /// Render the RGBA image for `phase in [0, 1)`.
    fn frame(&self, phase: f64) -> RgbaImage;

    /// Optional deterministic state key for `phase`; frames sharing the same key
    /// are guaranteed identical and need only be rendered once.
    fn state_key(&self, _phase: f64) -> Option<u64> {
        None
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct FitKey {
    index: usize,
    w: u32,
    h: u32,
    anchor_bits: u64,
    clean: bool,
}

/// Shared configuration and cached image helpers used by all 16 styles.
pub struct CoverContext {
    pub w: u32,
    pub h: u32,
    pub s: f64,
    pub pictures: Vec<Picture>,
    pub count: usize,
    pub title: (String, String),
    fonts: (FontData, FontData),
    spec: TypeSpec,
    accent: Option<[u8; 3]>,
    pub tint: [u8; 3],
    pub blur_size: f64,
    pub ratio: f64,
    display_font: Option<FontData>,
    fits: Mutex<HashMap<FitKey, (RgbaImage, f64, f64)>>,
}

impl CoverContext {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        size: (u32, u32),
        pictures: Vec<Picture>,
        title: (String, String),
        fonts: (FontData, FontData),
        spec: TypeSpec,
        accent: Option<[u8; 3]>,
        tint: [u8; 3],
        blur_size: f64,
        color_ratio: f64,
        _animated: bool,
        display_font: Option<FontData>,
    ) -> Self {
        let count = pictures.len();
        Self {
            w: size.0,
            h: size.1,
            s: f64::from(size.1) / 1080.0,
            pictures,
            count,
            title,
            fonts,
            spec,
            accent,
            tint,
            blur_size,
            ratio: color_ratio.clamp(0.0, 1.0),
            display_font,
            fits: Mutex::new(HashMap::new()),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    pub fn picture(&self, index: usize) -> &Picture {
        &self.pictures[index % self.count]
    }

    pub fn accent(&self) -> Option<[u8; 3]> {
        self.accent
    }

    pub fn accent_rgb(&self) -> [u8; 3] {
        self.accent.unwrap_or(MINT)
    }

    pub fn sub_font(&self) -> &FontData {
        &self.fonts.1
    }

    pub fn display_font(&self) -> &FontData {
        self.display_font.as_ref().unwrap_or(&self.fonts.0)
    }

    pub fn title_offset_y(&self) -> f64 {
        f64::from(self.spec.offset_y) * self.s
    }

    pub fn sub_size_px(&self) -> f64 {
        f64::from(self.spec.sub_size) * self.s
    }

    pub fn title_spacing_px(&self) -> f64 {
        f64::from(self.spec.spacing) * self.s
    }

    pub fn vertical_layout(&self, max_w: f64, max_h: f64, gap_ratio: f32) -> VerticalBlock {
        VerticalBlock::build(
            (&self.title.0, &self.title.1),
            (&self.fonts.0, &self.fonts.1),
            &self.spec,
            self.s as f32,
            max_w,
            max_h,
            gap_ratio,
        )
    }

    pub fn framed(
        &self,
        index: usize,
        size: (u32, u32),
        anchor: f64,
        clean: bool,
    ) -> (RgbaImage, f64, f64) {
        let sw = size.0.max(1);
        let sh = size.1.max(1);
        let idx = index % self.count;
        let key = FitKey {
            index: idx,
            w: sw,
            h: sh,
            anchor_bits: anchor.to_bits(),
            clean,
        };
        if let Ok(guard) = self.fits.lock()
            && let Some(hit) = guard.get(&key)
        {
            return hit.clone();
        }
        let computed = self.picture(idx).framed((sw, sh), anchor, 0.36, clean);
        if let Ok(mut guard) = self.fits.lock() {
            guard.insert(key, computed.clone());
        }
        computed
    }

    pub fn fit(&self, index: usize, size: (u32, u32), anchor: f64, clean: bool) -> RgbaImage {
        self.framed(index, size, anchor, clean).0
    }

    pub fn layout(&self, max_width: f64, part: TitlePart, size_factor: f32) -> TitleLayout {
        TitleLayout::new(
            (&self.title.0, &self.title.1),
            (&self.fonts.0, &self.fonts.1),
            &self.spec,
            self.s as f32,
            max_width,
            part,
            size_factor,
        )
    }

    pub fn base_color(&self) -> [u8; 3] {
        mix(INK, self.tint, 0.05 * self.ratio)
    }

    pub fn text_shadow(&self, alpha: u8) -> TextShadow {
        TextShadow {
            color: [0, 0, 0, alpha],
            radius: self.h as f32 * 0.012,
            offset: self.h as f32 * 0.004,
        }
    }

    pub fn has_sub(&self) -> bool {
        !self.title.1.trim().is_empty()
    }

    pub fn scrim_strength(&self) -> f64 {
        0.72 + 0.35 * self.ratio
    }

    pub fn backdrop(&self, index: usize, brightness: f64) -> RgbaImage {
        let radius = (self.blur_size * 0.9 * self.s).max(2.0) as f32;
        let cover = self.picture(index).cover(self.size());
        let blurred = gaussian_blur_rgba(&cover, radius);
        adjust_brightness(&blurred, brightness)
    }

    pub fn label(
        &self,
        solid: bool,
        max_width: Option<f64>,
        fill: Option<[u8; 3]>,
        ink: Option<[u8; 3]>,
    ) -> Option<RgbaImage> {
        if !self.has_sub() {
            return None;
        }
        let sub = self.layout(
            max_width.unwrap_or(f64::from(self.w) * 0.6),
            TitlePart::Sub,
            1.0,
        );
        let font_size = f64::from(self.spec.sub_size) * self.s;
        let pad_x = font_size * 0.52;
        let pad_y = font_size * 0.36;
        let width = ((f64::from(sub.sub_width) + pad_x * 2.0) as u32).max(4);
        let height = ((f64::from(sub.height) + pad_y * 2.0) as u32).max(4);
        let radius = ((f64::from(height) * 0.26) as f32).max(2.0);
        let color = fill.unwrap_or(GHOST_WHITE);
        let mut text_color = ink.unwrap_or(color);
        let mut layer = rgba_new(width, height);
        if solid {
            let mask = rounded_mask(width, height, radius);
            paste_solid_masked(&mut layer, [color[0], color[1], color[2], 255], &mask, 0, 0);
            text_color = ink.unwrap_or(CARD);
        } else {
            let border = border_layer(
                width,
                height,
                radius,
                [color[0], color[1], color[2], 215],
                (3.0 * self.s).max(1.0) as f32,
            );
            alpha_composite(&mut layer, &border);
        }
        let rendered = sub.render(
            (width, height),
            pad_x,
            pad_y - f64::from(sub.offset_y),
            TextAlign::Left,
            [text_color[0], text_color[1], text_color[2], 255],
            [text_color[0], text_color[1], text_color[2], 255],
            None,
        );
        alpha_composite(&mut layer, &rendered);
        Some(layer)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn title_block(
        &self,
        max_width: f64,
        sub_style: Option<&str>,
        button: bool,
        main_fill: [u8; 3],
        sub_fill: Option<[u8; 3]>,
        shadow: Option<TextShadow>,
        main_factor: f32,
        align: TextAlign,
    ) -> (RgbaImage, f64, f64) {
        let s = self.s;
        let margin = (60.0 * s) as i32;
        let margin_f = f64::from(margin);
        let main = self.layout(max_width, TitlePart::Main, main_factor);
        let gap = if !main.main_lines.is_empty() {
            f64::from(self.spec.spacing) * s
        } else {
            0.0
        };
        let mut chip_h = (f64::from(self.spec.sub_size) * s * 1.72) as u32;

        let mut items: Vec<RgbaImage> = Vec::new();
        let tag = if sub_style == Some("tag") {
            self.label(
                false,
                Some(max_width),
                Some(sub_fill.unwrap_or(GHOST_WHITE)),
                None,
            )
        } else {
            None
        };
        if let Some(ref t) = tag {
            chip_h = t.height();
        }
        if button {
            items.push(play_chip(chip_h, None, GHOST_WHITE, CARD));
        }
        if let Some(t) = tag {
            items.push(t);
        }
        let text = if sub_style == Some("text") && self.has_sub() {
            Some(self.layout(max_width, TitlePart::Sub, 1.0))
        } else {
            None
        };

        let row_h = items
            .iter()
            .map(RgbaImage::height)
            .chain(text.as_ref().map(|t| t.height as u32))
            .max()
            .unwrap_or(0);
        let ink_h = f64::from(main.main_height)
            + if row_h > 0 {
                gap + f64::from(row_h)
            } else {
                0.0
            };
        let width = ((max_width as i32) + margin * 2).max(1) as u32;
        let height = ((ink_h as i32) + margin * 2).max(1) as u32;
        let mut layer = rgba_new(width, height);

        if !main.main_lines.is_empty() {
            let main_img = main.render(
                (width, height),
                margin_f,
                margin_f - f64::from(main.offset_y),
                align,
                [main_fill[0], main_fill[1], main_fill[2], 255],
                [main_fill[0], main_fill[1], main_fill[2], 255],
                shadow,
            );
            alpha_composite(&mut layer, &main_img);
        }

        let row_y = margin_f + f64::from(main.main_height) + gap;
        let mut cursor = margin_f;
        if align == TextAlign::Center && !items.is_empty() {
            let total: f64 = items.iter().map(|i| f64::from(i.width())).sum::<f64>()
                + 18.0 * s * (items.len().saturating_sub(1)) as f64;
            cursor += (max_width - total) * 0.5;
        }
        for item in &items {
            composite_at(
                &mut layer,
                item,
                cursor,
                row_y + (f64::from(row_h) - f64::from(item.height())) * 0.5,
            );
            cursor += f64::from(item.width()) + 18.0 * s;
        }
        if let Some(sub) = text {
            let col = sub_fill.unwrap_or(SILVER);
            let sub_img = sub.render(
                (width, height),
                cursor,
                row_y - f64::from(sub.offset_y),
                align,
                [col[0], col[1], col[2], 255],
                [col[0], col[1], col[2], 255],
                shadow,
            );
            alpha_composite(&mut layer, &sub_img);
        }

        (layer, margin_f, ink_h)
    }
}

// ---------------------------------------------------------------- Timeline & Analytic Helpers

#[inline]
pub fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

#[inline]
pub fn smooth(v: f64) -> f64 {
    let v = clamp01(v);
    v * v * (3.0 - 2.0 * v)
}

#[inline]
pub fn ease(value: f64) -> f64 {
    let v = clamp01(value);
    0.5 - 0.5 * (PI * v).cos()
}

#[inline]
pub fn ease_in_out(value: f64) -> f64 {
    let v = clamp01(value);
    if v < 0.5 {
        4.0 * v * v * v
    } else {
        1.0 - (-2.0 * v + 2.0).powi(3) * 0.5
    }
}

#[inline]
pub fn ease_out(value: f64) -> f64 {
    let v = clamp01(value);
    1.0 - (1.0 - v).powi(3)
}

#[inline]
pub fn ease_back(value: f64, overshoot: f64) -> f64 {
    let v = clamp01(value) - 1.0;
    1.0 + (overshoot + 1.0) * v * v * v + overshoot * v * v
}

pub fn beats<F: Fn(f64) -> f64>(
    phase: f64,
    count: usize,
    hold: f64,
    curve: F,
) -> (usize, usize, f64) {
    let count = count.max(1);
    let position = phase.rem_euclid(1.0) * count as f64;
    let current = (position.floor() as usize) % count;
    let local = position - position.floor();
    let progress = if local > hold {
        curve((local - hold) / (1.0 - hold))
    } else {
        0.0
    };
    (current, (current + 1) % count, progress)
}

#[inline]
pub fn breathe(phase: f64, cycles: f64, amount: f64) -> f64 {
    1.0 + amount * (0.5 - 0.5 * (phase * 2.0 * PI * cycles).cos())
}

/// Generate a diagonal soft light sheen across `(w, h)` when active.
pub fn sweep(
    size: (u32, u32),
    t: f64,
    phase: f64,
    strength: f64,
    period: f64,
    slant: f64,
) -> Option<RgbaImage> {
    let amount = 0.5 + 0.5 * ((t / period + phase) * 2.0 * PI).sin();
    if amount < 0.16 {
        return None;
    }
    let (w, h) = size;
    let center = -0.35 + amount * 1.7;
    let fade = ((amount - 0.1) * 2.2).min(1.0);
    let mut alpha = vec![0.0f32; (w * h) as usize];
    let wm1 = (w.saturating_sub(1)).max(1) as f64;
    let hm1 = (h.saturating_sub(1)).max(1) as f64;
    for y in 0..h {
        let yn = f64::from(y) / hm1;
        let row = (y as usize) * (w as usize);
        for x in 0..w {
            let xn = f64::from(x) / wm1;
            let d = ((xn + yn * slant) - center) / 0.17;
            let band = (-(d * d)).exp();
            alpha[row + x as usize] = (band * strength * fade).clamp(0.0, 1.0) as f32;
        }
    }
    Some(rgba_from_alpha([255, 255, 255], &alpha, w, h))
}

/// Soft light sheen clipped by a grayscale rounded mask.
pub fn glass_sheen(
    size: (u32, u32),
    mask: &GrayImage,
    phase: f64,
    period: f64,
    offset: f64,
    strength: f64,
) -> Option<RgbaImage> {
    let sheen = sweep(size, phase, offset, strength, period, 0.35)?;
    let mut clipped = rgba_new(size.0, size.1);
    crate::gfx::paste_masked(&mut clipped, &sheen, mask, 0, 0);
    Some(clipped)
}

/// Construct the requested style (`1..=16`).
pub fn build_cover(index: u8, ctx: CoverContext) -> Result<Box<dyn Cover>> {
    match index {
        1..=8 => classic::build(index, ctx),
        9..=12 => poster::build(index, ctx),
        13..=16 => extra::build(index, ctx),
        _ => bail!("Unknown style index: {index}"),
    }
}
