//! Title measurement, wrapping, ink-aligned layout (`TitleLayout`), and vertical text
//! (`VerticalBlock`).

use image::GrayImage;
use image::RgbaImage;

use super::FontData;
use super::draw_text_rgba;
use super::glyph_ink_bounds;
use super::is_cjk_text;
use super::text_vertical_ink;
use super::tracked_width;
use crate::catalog::TypeSpec;
use crate::filter::gaussian_blur_luma;
use crate::gfx::alpha_composite;
use crate::gfx::composite_at;
use crate::gfx::get_alpha;
use crate::gfx::put_alpha;
use crate::gfx::rgba_new;
use crate::gfx::scale_luma;
use crate::warp::Resample;
use crate::warp::resize_rgba;

const SUPERSAMPLE: u32 = 2;
const MAIN_MIN_SCALE: f32 = 0.56;

fn wide_tracking_multiplier(char_count: usize) -> f32 {
    match char_count {
        1 => 0.0,
        2 => 1.5,
        3 => 1.15,
        _ => 1.0,
    }
}

/// Which parts of a title pair (`main`, `sub`) to include in a layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitlePart {
    Main,
    Sub,
}

/// Horizontal text alignment inside `max_width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
}

/// Drop shadow specification `(color_rgba, blur_radius, offset)`.
#[derive(Debug, Clone, Copy)]
pub struct TextShadow {
    pub color: [u8; 4],
    pub radius: f32,
    pub offset: f32,
}

fn split_title(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').collect();
    if words.len() > 1 {
        let mut best: Option<(String, String)> = None;
        let mut best_gap = usize::MAX;
        for index in 1..words.len() {
            let first = words[..index].join(" ");
            let second = words[index..].join(" ");
            let gap = first.chars().count().abs_diff(second.chars().count());
            if gap < best_gap {
                best_gap = gap;
                best = Some((first, second));
            }
        }
        if let Some((a, b)) = best {
            return vec![a, b];
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let mid = chars.len().div_ceil(2);
    vec![chars[..mid].iter().collect(), chars[mid..].iter().collect()]
}

fn wrap_words(
    font: &FontData,
    size: f32,
    text: &str,
    tracking: f32,
    max_width: f32,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if !current.is_empty() && tracked_width(font, size, &candidate, tracking) > max_width {
            lines.push(current);
            current = word.to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn line_bearings(font: &FontData, size: f32, line: &str) -> (f32, f32) {
    let mut chars = line.chars();
    let Some(first) = chars.next() else {
        return (0.0, 0.0);
    };
    let last = chars.last().unwrap_or(first);
    let left = glyph_ink_bounds(font, size, first).map_or(0.0, |b| b.left);
    let last_adv = font
        .as_ref()
        .glyph_metrics(&[])
        .scale(size)
        .advance_width(font.as_ref().charmap().map(last));
    let right = glyph_ink_bounds(font, size, last).map_or(0.0, |b| last_adv - b.right);
    (left, right)
}

fn line_ink_width(font: &FontData, size: f32, line: &str, tracking: f32) -> f32 {
    if line.is_empty() {
        return 0.0;
    }
    let (left, right) = line_bearings(font, size, line);
    (tracked_width(font, size, line, tracking) - left - right).max(0.0)
}

/// Measured and wrapped cover title layout (with 2x supersampling).
pub struct TitleLayout {
    pub main_lines: Vec<String>,
    pub sub_lines: Vec<String>,
    pub main_font: FontData,
    pub sub_font: FontData,
    pub main_size_ss: f32,
    pub sub_size_ss: f32,
    pub main_tracking: f32,
    pub sub_tracking: f32,
    pub main_baselines: Vec<f32>,
    pub sub_baselines: Vec<f32>,
    pub sub_width: f32,
    pub height: f32,
    pub main_height: f32,
    pub offset_y: f32,
    pub max_width_ss: f32,
}

impl TitleLayout {
    pub fn new(
        title: (&str, &str),
        fonts: (&FontData, &FontData),
        spec: &TypeSpec,
        scale: f32,
        max_width: f64,
        part: TitlePart,
        size_factor: f32,
    ) -> Self {
        let ss = SUPERSAMPLE as f32;
        let mut main_text = if part != TitlePart::Sub {
            title.0.trim().to_string()
        } else {
            String::new()
        };
        let mut sub_text = if part != TitlePart::Main {
            title.1.trim().to_string()
        } else {
            String::new()
        };

        let is_cjk = is_cjk_text(&main_text);
        if spec.main_upper && !is_cjk {
            main_text = main_text.to_uppercase();
        }
        if spec.sub_upper {
            sub_text = sub_text.to_uppercase();
        }

        let mut main_tracking_ratio = if !is_cjk {
            spec.main_tracking_latin
        } else if spec.main_tracking > 0.0 {
            let char_len = main_text.chars().filter(|&c| c != ' ').count();
            spec.main_tracking * wide_tracking_multiplier(char_len)
        } else {
            spec.main_tracking
        };

        let max_width_ss = (max_width as f32) * ss;
        let base_main_size = (spec.main_size * scale * size_factor).max(1.0) * ss;
        let base_sub_size = (spec.sub_size * scale * size_factor).max(1.0) * ss;

        let (main_lines, main_size_ss) = fit_main(
            fonts.0,
            &main_text,
            base_main_size,
            &mut main_tracking_ratio,
            max_width_ss,
        );
        let main_tracking = main_size_ss * main_tracking_ratio;

        let (sub_lines, sub_size_ss, sub_tracking) = fit_sub(
            fonts.1,
            &sub_text,
            base_sub_size,
            spec.sub_tracking,
            max_width_ss,
        );

        let sub_width = sub_lines
            .iter()
            .map(|l| line_ink_width(fonts.1, sub_size_ss, l, sub_tracking))
            .fold(0.0f32, f32::max)
            / ss;

        let spacing_ss = spec.spacing.max(0.0) * scale * ss;
        let line_gap_ss = spec.sub_line_gap.max(0.0) * scale * ss;

        let mut main_baselines = Vec::with_capacity(main_lines.len());
        let mut cursor = 0.0f32;
        let mut ink_bottom = 0.0f32;
        let main_step = main_size_ss * spec.line_height;
        for (idx, line) in main_lines.iter().enumerate() {
            let (top, bottom) = text_vertical_ink(fonts.0, main_size_ss, line);
            cursor = if idx == 0 { -top } else { cursor + main_step };
            main_baselines.push(cursor);
            ink_bottom = cursor + bottom;
        }
        let main_bottom_ss = ink_bottom;
        let mut block_bottom = ink_bottom;
        let mut sub_baselines = Vec::with_capacity(sub_lines.len());

        if !sub_lines.is_empty() {
            let sub_step = sub_size_ss * 1.06 + line_gap_ss;
            for (idx, line) in sub_lines.iter().enumerate() {
                let (top, bottom) = text_vertical_ink(fonts.1, sub_size_ss, line);
                if idx == 0 {
                    let sub_top_ss = block_bottom
                        + if main_lines.is_empty() {
                            0.0
                        } else {
                            spacing_ss
                        };
                    cursor = sub_top_ss - top;
                } else {
                    cursor += sub_step;
                }
                sub_baselines.push(cursor);
                ink_bottom = cursor + bottom;
            }
            block_bottom = ink_bottom;
        }

        Self {
            main_lines,
            sub_lines,
            main_font: fonts.0.clone(),
            sub_font: fonts.1.clone(),
            main_size_ss,
            sub_size_ss,
            main_tracking,
            sub_tracking,
            main_baselines,
            sub_baselines,
            sub_width,
            height: block_bottom / ss,
            main_height: main_bottom_ss / ss,
            offset_y: spec.offset_y * scale,
            max_width_ss,
        }
    }

    fn line_pen(
        &self,
        font: &FontData,
        size: f32,
        line: &str,
        tracking: f32,
        x_origin: f32,
        align: TextAlign,
    ) -> f32 {
        let (left, right) = line_bearings(font, size, line);
        let ink_w = (tracked_width(font, size, line, tracking) - left - right).max(0.0);
        match align {
            TextAlign::Center => x_origin + (self.max_width_ss - ink_w) * 0.5 - left,
            TextAlign::Left => x_origin - left,
        }
    }

    /// Render the title block onto a canvas-sized RGBA layer at `(x, y)`.
    pub fn render(
        &self,
        canvas_size: (u32, u32),
        x: f64,
        y: f64,
        align: TextAlign,
        main_fill: [u8; 4],
        sub_fill: [u8; 4],
        shadow: Option<TextShadow>,
    ) -> RgbaImage {
        let ss = SUPERSAMPLE;
        let ss_f = ss as f32;
        let y_pos = y as f32 + self.offset_y;
        let pad = (self.main_size_ss.max(self.sub_size_ss) / ss_f * 0.4) as i32 + 2;
        let left = (x as i32 - pad).max(0);
        let top = (y_pos as i32 - pad).max(0);
        let right =
            (((x as f32) + self.max_width_ss / ss_f) as i32 + pad + 1).min(canvas_size.0 as i32);
        let bottom = ((y_pos + self.height) as i32 + pad + 1).min(canvas_size.1 as i32);

        let mut full = rgba_new(canvas_size.0, canvas_size.1);
        if right <= left || bottom <= top {
            return full;
        }

        let region_w = (right - left) as u32;
        let region_h = (bottom - top) as u32;
        let mut layer = rgba_new(region_w * ss, region_h * ss);
        let x_origin = (x as f32 - left as f32) * ss_f;
        let y_origin = (y_pos - top as f32) * ss_f;

        for (line, &baseline) in self.main_lines.iter().zip(&self.main_baselines) {
            let pen = self.line_pen(
                &self.main_font,
                self.main_size_ss,
                line,
                self.main_tracking,
                x_origin,
                align,
            );
            draw_text_rgba(
                &mut layer,
                &self.main_font,
                self.main_size_ss,
                line,
                pen,
                y_origin + baseline,
                self.main_tracking,
                main_fill,
            );
        }

        for (line, &baseline) in self.sub_lines.iter().zip(&self.sub_baselines) {
            let pen = self.line_pen(
                &self.sub_font,
                self.sub_size_ss,
                line,
                self.sub_tracking,
                x_origin,
                align,
            );
            draw_text_rgba(
                &mut layer,
                &self.sub_font,
                self.sub_size_ss,
                line,
                pen,
                y_origin + baseline,
                self.sub_tracking,
                sub_fill,
            );
        }

        let down = resize_rgba(&layer, region_w, region_h, Resample::Lanczos);
        composite_at(&mut full, &down, f64::from(left), f64::from(top));

        let Some(sh) = shadow else {
            return full;
        };
        let alpha = get_alpha(&full);
        let blurred = gaussian_blur_luma(&alpha, sh.radius.max(0.6));
        let scaled = scale_luma(&blurred, f64::from(sh.color[3]) / 255.0);
        let mut ink = rgba_new(canvas_size.0, canvas_size.1);
        for p in ink.pixels_mut() {
            p.0[0] = sh.color[0];
            p.0[1] = sh.color[1];
            p.0[2] = sh.color[2];
        }
        put_alpha(&mut ink, &scaled);
        let mut shadowed = rgba_new(canvas_size.0, canvas_size.1);
        composite_at(
            &mut shadowed,
            &ink,
            f64::from(sh.offset),
            f64::from(sh.offset),
        );
        alpha_composite(&mut shadowed, &full);
        shadowed
    }
}

fn fit_main(
    font: &FontData,
    text: &str,
    size: f32,
    main_tracking_ratio: &mut f32,
    max_width_ss: f32,
) -> (Vec<String>, f32) {
    if text.is_empty() {
        return (Vec::new(), size);
    }
    let full_ratio = *main_tracking_ratio;
    let mut current = size;
    while current > size * MAIN_MIN_SCALE {
        let progress = (size - current) / (size * (1.0 - MAIN_MIN_SCALE));
        let ratio = if full_ratio > 0.0 {
            full_ratio * (1.0 - 0.8 * progress)
        } else {
            full_ratio
        };
        let tracking = current * ratio;
        if tracked_width(font, current, text, tracking) <= max_width_ss {
            *main_tracking_ratio = ratio;
            return (vec![text.to_string()], current);
        }
        current *= 0.95;
    }

    if !text.contains(' ') && !is_cjk_text(text) {
        while current >= 8.0 {
            if tracked_width(font, current, text, current * full_ratio) <= max_width_ss {
                return (vec![text.to_string()], current);
            }
            current *= 0.95;
        }
        return (vec![text.to_string()], current.max(8.0));
    }

    let lines = split_title(text);
    current = size * 0.8;
    loop {
        let widest = lines
            .iter()
            .map(|l| tracked_width(font, current, l, current * full_ratio))
            .fold(0.0f32, f32::max);
        if widest <= max_width_ss || current < 8.0 {
            return (lines, current);
        }
        current *= 0.95;
    }
}

fn fit_sub(
    font: &FontData,
    text: &str,
    size: f32,
    base_tracking_ratio: f32,
    max_width_ss: f32,
) -> (Vec<String>, f32, f32) {
    if text.is_empty() {
        return (Vec::new(), size, size * base_tracking_ratio);
    }
    let mut lines = vec![text.to_string()];
    let mut final_size = size;
    let mut final_tracking = size * base_tracking_ratio;
    for (line_limit, floor) in [(1usize, 0.72f32), (2usize, 0.4f32)] {
        let mut current = size;
        while current >= size * floor {
            let tracking = current * base_tracking_ratio;
            lines = wrap_words(font, current, text, tracking, max_width_ss);
            let widest = lines
                .iter()
                .map(|l| tracked_width(font, current, l, tracking))
                .fold(0.0f32, f32::max);
            final_size = current;
            final_tracking = tracking;
            if lines.len() <= line_limit && widest <= max_width_ss {
                return (lines, final_size, final_tracking);
            }
            current *= 0.95;
        }
    }
    (lines, final_size, final_tracking)
}

/// Vertical museum plaque typography for Style 12 (`展墙`).
pub struct VerticalBlock {
    main_chars: Vec<char>,
    sub: String,
    main_font: FontData,
    sub_font: FontData,
    size: f32,
    columns: Vec<Vec<char>>,
    step: f32,
    gap: f32,
    sub_tracking: f32,
    pub height: f64,
}

impl VerticalBlock {
    pub fn build(
        title: (&str, &str),
        fonts: (&FontData, &FontData),
        spec: &TypeSpec,
        scale: f32,
        max_width: f64,
        max_height: f64,
        sub_tracking: f32,
    ) -> Self {
        let main_str: String = title.0.split_whitespace().collect();
        let main_chars: Vec<char> = main_str.chars().collect();
        let sub: String = title
            .1
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_uppercase();

        let main_size = spec.main_size * scale;
        let mut size = main_size;
        let mut chosen = None;
        while size >= main_size * 0.34 {
            let step = size * 1.04;
            let rows = if main_chars.is_empty() {
                1
            } else {
                ((max_height as f32 / step).floor() as usize).max(1)
            };
            let columns: Vec<Vec<char>> = main_chars.chunks(rows).map(<[char]>::to_vec).collect();
            let gap = size * 0.30;
            let mut width =
                columns.len() as f32 * step + columns.len().saturating_sub(1) as f32 * gap;
            if !sub.is_empty() {
                width += size * 0.30 * 1.8 + size * 0.5;
            }
            if f64::from(width) <= max_width {
                chosen = Some((size, columns, step, gap));
                break;
            }
            size *= 0.96;
        }
        let (size, columns, step, gap) = chosen.unwrap_or_else(|| {
            let s = main_size * 0.34;
            let cols = if main_chars.is_empty() {
                Vec::new()
            } else {
                vec![main_chars.clone()]
            };
            (s, cols, s * 1.04, 0.0)
        });
        let max_col_len = columns.iter().map(Vec::len).max().unwrap_or(1);
        let height = f64::from(max_col_len as f32 * step);

        Self {
            main_chars,
            sub,
            main_font: fonts.0.clone(),
            sub_font: fonts.1.clone(),
            size,
            columns,
            step,
            gap,
            sub_tracking,
            height,
        }
    }

    fn sub_strip(&self, sub_size: f32) -> GrayImage {
        let tracking = sub_size * self.sub_tracking;
        let total = tracked_width(&self.sub_font, sub_size, &self.sub, tracking);
        let w = ((total + sub_size * 1.2) as u32).max(2);
        let h = ((sub_size * 1.8) as u32).max(2);
        let mut strip = GrayImage::new(w, h);
        let pen = sub_size * 0.6;
        let (top, bot) = text_vertical_ink(&self.sub_font, sub_size, &self.sub);
        let baseline = (h as f32) * 0.5 - (top + bot) * 0.5;
        super::draw_text_luma(
            &mut strip,
            &self.sub_font,
            sub_size,
            &self.sub,
            pen,
            baseline,
            tracking,
            255,
        );
        image::imageops::rotate90(&strip)
    }

    pub fn render(&self, fill: [u8; 4], sub_fill: [u8; 4]) -> RgbaImage {
        let _ = &self.main_chars;
        let size = self.size;
        let sub_img = if !self.sub.is_empty() {
            Some(self.sub_strip(size * 0.30))
        } else {
            None
        };
        let column_w = self.columns.len() as f32 * self.step
            + self.columns.len().saturating_sub(1) as f32 * self.gap;
        let mask_w = ((column_w + size * 0.8) as u32).max(1);
        let mask_h = ((self.height as f32 + size * 1.2) as u32).max(1);
        let mut main_mask = GrayImage::new(mask_w, mask_h);
        for (index, col) in self.columns.iter().enumerate() {
            let cx = column_w - index as f32 * (self.step + self.gap) - self.step * 0.5;
            for (row, &ch) in col.iter().enumerate() {
                let s = ch.to_string();
                let adv = tracked_width(&self.main_font, size, &s, 0.0);
                let (top, bot) = text_vertical_ink(&self.main_font, size, &s);
                let cy = size * 0.1 + row as f32 * self.step + self.step * 0.5;
                let pen_x = cx - adv * 0.5;
                let baseline_y = cy - (top + bot) * 0.5;
                super::draw_text_luma(
                    &mut main_mask,
                    &self.main_font,
                    size,
                    &s,
                    pen_x,
                    baseline_y,
                    0.0,
                    255,
                );
            }
        }

        let mut layer = crate::gfx::rgba_filled(mask_w, mask_h, [fill[0], fill[1], fill[2], 0]);
        put_alpha(&mut layer, &main_mask);
        if let Some(sub) = sub_img {
            let mut sub_layer =
                crate::gfx::rgba_filled(mask_w, mask_h, [sub_fill[0], sub_fill[1], sub_fill[2], 0]);
            let mut sub_mask = GrayImage::new(mask_w, mask_h);
            crate::gfx::paste_luma(
                &mut sub_mask,
                &sub,
                (column_w + size * 0.20) as i64,
                (size * 0.02) as i64,
            );
            put_alpha(&mut sub_layer, &sub_mask);
            alpha_composite(&mut layer, &sub_layer);
        }
        layer
    }
}
