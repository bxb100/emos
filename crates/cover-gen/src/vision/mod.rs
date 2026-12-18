//! Material loading, face-aware framing (`Source`, `Picture`), and parallel preprocessing.

pub mod eye;
pub mod faces;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use faces::FaceBox;
use faces::detect_faces;
use image::Rgba;
use image::RgbaImage;
use rayon::prelude::*;
use tracing::warn;

use crate::color::extract_tint;
use crate::color::hue_peaks;
use crate::color::rgb_to_hsv;
use crate::color::signature;
use crate::filter::adjust_brightness;
use crate::filter::gaussian_blur_rgba;
use crate::gfx::composite_at;
use crate::gfx::paste_masked;
use crate::warp::Resample;
use crate::warp::crop_resize_rgba;
use crate::warp::fit_rgba;
use crate::warp::resize_rgba;

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp"];
const ALT_SUFFIX: &str = ".alt";
const TRIVIAL_LOSS: f64 = 0.04;
const MIN_KEEP_FOR_WIDE: f64 = 0.6;
const WINDOW_STEPS: usize = 81;

/// Head region `(x0, y0, x1, y1, weight)` in normalized coordinates.
#[derive(Debug, Clone, Copy)]
pub struct HeadBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub weight: f64,
}

/// One loaded source image with lazy face-detection and content-profile caches.
pub struct Source {
    image: RgbaImage,
    pub width: u32,
    pub height: u32,
    pub aspect: f64,
    key: Option<String>,
    assets_dir: PathBuf,
    heads_cache: OnceLock<Vec<HeadBox>>,
    profiles_cache: OnceLock<(Vec<f64>, Vec<f64>)>,
}

impl Source {
    pub fn new(image: RgbaImage, key: Option<String>, assets_dir: PathBuf) -> Self {
        let (width, height) = image.dimensions();
        let aspect = f64::from(width) / f64::from(height).max(1.0);
        Self {
            image,
            width,
            height,
            aspect,
            key,
            assets_dir,
            heads_cache: OnceLock::new(),
            profiles_cache: OnceLock::new(),
        }
    }

    pub fn extract_tint(&self) -> [u8; 3] {
        extract_tint(&self.image)
    }

    pub fn color_signature(&self) -> Option<(f64, f64)> {
        signature(&self.image)
    }

    pub fn hue_peaks(&self, limit: usize) -> Vec<(f64, f64, f64)> {
        hue_peaks(&self.image, limit)
    }

    pub fn best_eye_window(&self, target_aspect: f64) -> eye::EyePlacement {
        eye::find_best_eye_window(
            &self.assets_dir,
            &self.image,
            self.key.as_deref(),
            target_aspect,
            None,
        )
    }

    pub fn crop_resize(
        &self,
        norm_box: (f64, f64, f64, f64),
        w: u32,
        h: u32,
        resample: Resample,
    ) -> RgbaImage {
        let sw = f64::from(self.width);
        let sh = f64::from(self.height);
        crop_resize_rgba(
            &self.image,
            (
                norm_box.0 * sw,
                norm_box.1 * sh,
                norm_box.2 * sw,
                norm_box.3 * sh,
            ),
            w,
            h,
            resample,
        )
    }

    /// Render the source proportionally inside `(w, h)` centered on a solid `bg` canvas.
    pub fn fit_contained(&self, size: (u32, u32), bg: [u8; 3]) -> RgbaImage {
        let w = size.0.max(1);
        let h = size.1.max(1);
        let ratio =
            (f64::from(w) / f64::from(self.width)).min(f64::from(h) / f64::from(self.height));
        let nw = ((f64::from(self.width) * ratio).round() as u32).clamp(1, w);
        let nh = ((f64::from(self.height) * ratio).round() as u32).clamp(1, h);
        let shown = resize_rgba(&self.image, nw, nh, Resample::Lanczos);
        let mut canvas = RgbaImage::from_pixel(w, h, Rgba([bg[0], bg[1], bg[2], 255]));
        composite_at(
            &mut canvas,
            &shown,
            f64::from((w - nw) / 2),
            f64::from((h - nh) / 2),
        );
        canvas
    }

    /// Head regions ordered by descending visual weight.
    pub fn heads(&self) -> &[HeadBox] {
        self.heads_cache.get_or_init(|| {
            let faces: Vec<FaceBox> =
                detect_faces(&self.assets_dir, &self.image, self.key.as_deref(), false);
            if faces.is_empty() {
                return Vec::new();
            }
            let max_w = faces.iter().map(|f| f.x1 - f.x0).fold(0.0f64, f64::max);
            let largest = if max_w > 0.0 { max_w } else { 1.0 };
            let mut heads: Vec<HeadBox> = faces
                .iter()
                .map(|f| {
                    let w = f.x1 - f.x0;
                    let h = f.y1 - f.y0;
                    HeadBox {
                        x0: (f.x0 - w * 0.22).max(0.0),
                        y0: (f.y0 - h * 0.42).max(0.0),
                        x1: (f.x1 + w * 0.22).min(1.0),
                        y1: (f.y1 + h * 0.20).min(1.0),
                        weight: (w / largest).powf(1.5),
                    }
                })
                .collect();
            heads.sort_by(|a, b| b.weight.total_cmp(&a.weight));
            heads
        })
    }

    pub fn major_heads(&self) -> Vec<HeadBox> {
        self.heads()
            .iter()
            .copied()
            .filter(|h| h.weight >= 0.35)
            .collect()
    }

    fn profile(&self, axis: usize) -> &[f64] {
        let (px, py) = self.profiles_cache.get_or_init(|| {
            let thumb = resize_rgba(&self.image, 64, 64, Resample::Bilinear);
            let mut val = vec![0.0f64; 64 * 64];
            let mut sat = vec![0.0f64; 64 * 64];
            for (i, p) in thumb.pixels().enumerate() {
                let (_h, s, v) = rgb_to_hsv([p.0[0], p.0[1], p.0[2]]);
                val[i] = v * 255.0;
                sat[i] = s * 255.0;
            }
            let mut col_sum = vec![0.0f64; 64];
            let mut row_sum = vec![0.0f64; 64];
            for (y, row_acc) in row_sum.iter_mut().enumerate().take(64) {
                let poster_weight = if self.aspect < 1.0 {
                    1.0 - 0.55 * (y as f64 / 63.0)
                } else {
                    1.0
                };
                for (x, col_acc) in col_sum.iter_mut().enumerate().take(64) {
                    let idx = y * 64 + x;
                    let gx = if x == 0 {
                        0.0
                    } else {
                        (val[idx] - val[idx - 1]).abs()
                    };
                    let gy = if y == 0 {
                        0.0
                    } else {
                        (val[idx] - val[idx - 64]).abs()
                    };
                    let energy = (gx + gy + sat[idx] * 0.12) * poster_weight;
                    *col_acc += energy;
                    *row_acc += energy;
                }
            }
            (col_sum, row_sum)
        });
        if axis == 0 { px } else { py }
    }

    /// Optimal crop window `(x0, y0, x1, y1, focus_x, focus_y, major_inside)` for `aspect`.
    pub fn window(&self, aspect: f64, ideal_y: f64) -> (f64, f64, f64, f64, f64, f64, bool) {
        let axis = usize::from(self.aspect < aspect);
        let length = if axis == 0 {
            aspect / self.aspect
        } else {
            self.aspect / aspect
        };
        if length >= 1.0 - TRIVIAL_LOSS {
            let margin = (1.0 - length) * 0.5;
            let (x0, y0, x1, y1) = if axis == 0 {
                (margin, 0.0, 1.0 - margin, 1.0)
            } else {
                (0.0, margin, 1.0, 1.0 - margin)
            };
            return (x0, y0, x1, y1, 0.5, 0.42, true);
        }

        let heads = self.heads();
        let profile = self.profile(axis);
        let mut cumulative = Vec::with_capacity(profile.len() + 1);
        cumulative.push(0.0);
        let mut acc = 0.0;
        for &v in profile {
            acc += v;
            cumulative.push(acc);
        }
        let total = acc.max(1e-6);

        let interp = |pos_idx: f64| -> f64 {
            let clamped = pos_idx.clamp(0.0, profile.len() as f64);
            let lo = clamped.floor() as usize;
            let hi = (lo + 1).min(profile.len());
            let frac = clamped - lo as f64;
            cumulative[lo] * (1.0 - frac) + cumulative[hi] * frac
        };

        let weight_sum: f64 = heads.iter().map(|h| h.weight).sum();
        let mut best_start = 0.0;
        let mut best_score = f64::NEG_INFINITY;

        for step in 0..WINDOW_STEPS {
            let pos = (1.0 - length) * (step as f64) / ((WINDOW_STEPS - 1) as f64);
            let end = (pos + length).clamp(0.0, 1.0);
            let content =
                (interp(end * profile.len() as f64) - interp(pos * profile.len() as f64)) / total;

            let score = if !heads.is_empty() {
                let ideal = if axis == 0 { 0.5 } else { ideal_y };
                let mut s = content * 0.1;
                for h in heads {
                    let (low, high) = if axis == 0 {
                        (h.x0, h.x1)
                    } else {
                        (h.y0, h.y1)
                    };
                    let span = (high - low).max(1e-6);
                    let covered = (end.min(high) - pos.max(low)).max(0.0) / span;
                    let w = h.weight / weight_sum.max(1e-6);
                    s += w * (covered * covered - 2.0 * covered * (1.0 - covered));
                }
                let top = heads[0];
                let center = if axis == 0 {
                    (top.x0 + top.x1) * 0.5
                } else {
                    (top.y0 + top.y1) * 0.5
                };
                s - 0.2 * ((center - pos) / length - ideal).abs()
            } else {
                let middle = (1.0 - length) * (if axis == 0 { 0.5 } else { 0.4 });
                content - 0.15 * (pos - middle).abs() / (1.0 - length).max(1e-6)
            };

            if score > best_score {
                best_score = score;
                best_start = pos;
            }
        }

        let end = best_start + length;
        let box_rect = if axis == 0 {
            (best_start, 0.0, end, 1.0)
        } else {
            (0.0, best_start, 1.0, end)
        };
        let mut focus = (0.5, 0.42);
        let inside: Vec<&HeadBox> = heads
            .iter()
            .filter(|h| {
                let (low, high) = if axis == 0 {
                    (h.x0, h.x1)
                } else {
                    (h.y0, h.y1)
                };
                low >= best_start - 0.005 && high <= end + 0.005
            })
            .collect();

        if let Some(main) = inside.first() {
            focus = (
                ((main.x0 + main.x1) * 0.5 - box_rect.0) / (box_rect.2 - box_rect.0),
                ((main.y0 + main.y1) * 0.5 - box_rect.1) / (box_rect.3 - box_rect.1),
            );
        } else if heads.is_empty() && axis == 0 {
            let first = (best_start * profile.len() as f64) as usize;
            let last =
                ((end * profile.len() as f64).ceil() as usize).clamp(first + 1, profile.len());
            let seg = &profile[first..last];
            let mut best_idx = 0usize;
            let mut best_conv = f64::NEG_INFINITY;
            for i in 0..seg.len() {
                let lo = i.saturating_sub(2);
                let hi = (i + 3).min(seg.len());
                let sum: f64 = seg[lo..hi].iter().sum();
                if sum > best_conv {
                    best_conv = sum;
                    best_idx = i;
                }
            }
            focus.0 = (best_idx as f64 + 0.5) / (seg.len().max(1) as f64);
        }

        let majors = self.major_heads();
        let major_inside = !majors.is_empty()
            && majors.iter().all(|h| {
                let (low, high) = if axis == 0 {
                    (h.x0, h.x1)
                } else {
                    (h.y0, h.y1)
                };
                low >= best_start - 0.005 && high <= end + 0.005
            });

        (
            box_rect.0,
            box_rect.1,
            box_rect.2,
            box_rect.3,
            focus.0,
            focus.1,
            major_inside,
        )
    }

    pub fn crop(&self, size: (u32, u32), window: (f64, f64, f64, f64)) -> RgbaImage {
        let box_px = (
            window.0 * f64::from(self.width),
            window.1 * f64::from(self.height),
            window.2 * f64::from(self.width),
            window.3 * f64::from(self.height),
        );
        crop_resize_rgba(&self.image, box_px, size.0, size.1, Resample::Lanczos)
    }

    pub fn blurred_fill(&self, size: (u32, u32), brightness: f64) -> RgbaImage {
        let small = fit_rgba(
            &self.image,
            (size.0 / 4).max(1),
            (size.1 / 4).max(1),
            Resample::Bilinear,
        );
        let sigma = (f32::from(size.1 as u16) / 4.0 * 0.07).max(2.0);
        let blurred = gaussian_blur_rgba(&small, sigma);
        let ground = resize_rgba(&blurred, size.0, size.1, Resample::Bicubic);
        adjust_brightness(&ground, brightness)
    }

    pub fn contained(&self, size: (u32, u32), anchor: f64) -> (RgbaImage, f64) {
        let (w, h) = size;
        let shown_w = ((f64::from(h) * self.aspect).round() as u32).max(1).min(w);
        let shown = resize_rgba(&self.image, shown_w, h, Resample::Lanczos);
        let left = (anchor * f64::from(w) - f64::from(shown_w) * 0.5)
            .clamp(0.0, f64::from(w - shown_w))
            .round() as i64;
        let mut canvas = self.blurred_fill(size, 0.5);

        let feather = (f64::from(shown_w) * 0.07).max(1.0);
        let mut row_mask = Vec::with_capacity(shown_w as usize);
        for col in 0..shown_w {
            let d = (f64::from(col).min(f64::from(shown_w - 1 - col)) / feather).clamp(0.0, 1.0);
            let smooth = d * d * (3.0 - 2.0 * d);
            row_mask.push((smooth * 255.0) as u8);
        }
        let mut mask_raw = Vec::with_capacity((shown_w * h) as usize);
        for _ in 0..h {
            mask_raw.extend_from_slice(&row_mask);
        }
        let mask = image::GrayImage::from_raw(shown_w, h, mask_raw).expect("mask size matches");
        paste_masked(&mut canvas, &shown, &mask, left, 0);
        let focus_x = (left as f64 + f64::from(shown_w) * 0.5) / f64::from(w);
        (canvas, focus_x)
    }
}

/// All candidate sources for a single media item (`1.jpg` and optional `1.alt.jpg`).
pub struct Picture {
    pub sources: Vec<Arc<Source>>,
}

impl Picture {
    pub fn main(&self) -> &Arc<Source> {
        &self.sources[0]
    }

    pub fn pick(&self, aspect: f64, clean: bool) -> &Arc<Source> {
        if clean && let Some(wide) = self.sources.iter().find(|s| s.aspect > 1.15) {
            return wide;
        }
        self.sources
            .iter()
            .min_by(|a, b| {
                (a.aspect / aspect)
                    .ln()
                    .abs()
                    .total_cmp(&(b.aspect / aspect).ln().abs())
            })
            .unwrap_or(&self.sources[0])
    }

    /// Frame this picture into `size`, returning `(image, focus_x, focus_y)`.
    pub fn framed(
        &self,
        size: (u32, u32),
        anchor: f64,
        ideal_y: f64,
        clean: bool,
    ) -> (RgbaImage, f64, f64) {
        let aspect = f64::from(size.0) / f64::from(size.1).max(1.0);
        let source = self.pick(aspect, clean);
        let w = source.window(aspect, ideal_y);
        let tall_in_wide = source.aspect <= 1.05 && source.aspect / aspect < MIN_KEEP_FOR_WIDE;
        if tall_in_wide && !w.6 {
            let (img, focus_x) = source.contained(size, anchor);
            return (img, focus_x, 0.42);
        }
        (source.crop(size, (w.0, w.1, w.2, w.3)), w.4, w.5)
    }

    /// Place an image behind a visibility mask (Style 3 `404`), aligning faces on glyph strokes.
    pub fn placed(
        &self,
        size: (u32, u32),
        visible: &[f32],
        cols: usize,
        rows: usize,
        clean: bool,
    ) -> RgbaImage {
        let aspect = f64::from(size.0) / f64::from(size.1).max(1.0);
        let source = self.pick(aspect, clean);
        let heads = source.major_heads();
        let heads: Vec<HeadBox> = heads.into_iter().take(4).collect();
        if heads.is_empty() {
            let w = source.window(aspect, 0.36);
            return source.crop(size, (w.0, w.1, w.2, w.3));
        }

        let stride = cols + 1;
        let mut integral = vec![0.0f64; (rows + 1) * stride];
        for r in 0..rows {
            let mut row_sum = 0.0f64;
            for c in 0..cols {
                row_sum += f64::from(visible[r * cols + c]);
                integral[(r + 1) * stride + c + 1] = integral[r * stride + c + 1] + row_sum;
            }
        }

        let seen = |x0: f64, y0: f64, x1: f64, y1: f64| -> f64 {
            let left = (x0.clamp(0.0, 1.0) * cols as f64) as usize;
            let right = (x1.clamp(0.0, 1.0) * cols as f64) as usize;
            let top = (y0.clamp(0.0, 1.0) * rows as f64) as usize;
            let bottom = (y1.clamp(0.0, 1.0) * rows as f64) as usize;
            if right <= left || bottom <= top {
                return 0.0;
            }
            integral[bottom * stride + right]
                - integral[top * stride + right]
                - integral[bottom * stride + left]
                + integral[top * stride + left]
        };

        let base_w = (aspect / source.aspect).min(1.0);
        let base_h = (source.aspect / aspect).min(1.0);
        let total_weight: f64 = heads.iter().map(|h| h.weight).sum::<f64>().max(1e-6);
        let mut best_score = f64::NEG_INFINITY;
        let mut best = (0.0, 0.0, base_w, base_h);

        for zoom in [1.0, 1.12, 1.25, 1.4, 1.6, 1.85, 2.15, 2.5] {
            let win_w = base_w / zoom;
            let win_h = base_h / zoom;
            for xi in 0..15 {
                let start_x = (1.0 - win_w) * (xi as f64 / 14.0);
                for yi in 0..11 {
                    let start_y = (1.0 - win_h) * (yi as f64 / 10.0);
                    let mut score = 0.0;
                    for h in &heads {
                        let hx0 = (h.x0 - start_x) / win_w;
                        let hx1 = (h.x1 - start_x) / win_w;
                        let hy0 = (h.y0 - start_y) / win_h;
                        let hy1 = (h.y1 - start_y) / win_h;
                        let head_cells =
                            ((hx1 - hx0) * (hy1 - hy0) * (rows * cols) as f64).max(1e-6);
                        let ex0 = hx0 + (hx1 - hx0) * 0.2;
                        let ex1 = hx0 + (hx1 - hx0) * 0.8;
                        let ey0 = hy0 + (hy1 - hy0) * 0.42;
                        let ey1 = hy0 + (hy1 - hy0) * 0.62;
                        let eye_cells =
                            ((ex1 - ex0) * (ey1 - ey0) * (rows * cols) as f64).max(1e-6);
                        score += (h.weight / total_weight)
                            * (0.6 * seen(ex0, ey0, ex1, ey1) / eye_cells
                                + 0.4 * seen(hx0, hy0, hx1, hy1) / head_cells);
                    }
                    let main = heads[0];
                    let height_in_frame = (main.y1 - main.y0) / win_h;
                    let center_x = ((main.x0 + main.x1) * 0.5 - start_x) / win_w;
                    score -= 0.3 * (height_in_frame - 0.85).abs() + 0.18 * (center_x - 0.5).abs();
                    if score > best_score {
                        best_score = score;
                        best = (start_x, start_y, start_x + win_w, start_y + win_h);
                    }
                }
            }
        }
        source.crop(size, best)
    }

    pub fn cover(&self, size: (u32, u32)) -> RgbaImage {
        let aspect = f64::from(size.0) / f64::from(size.1).max(1.0);
        let source = self.pick(aspect, false);
        let w = source.window(aspect, 0.36);
        source.crop(size, (w.0, w.1, w.2, w.3))
    }
}

/// Load a single image path, apply EXIF orientation, convert to RGBA, and resize within `limit`.
fn load_source(path: &Path, limit: u32, assets_dir: &Path) -> Option<Arc<Source>> {
    let reader = match image::ImageReader::open(path) {
        Ok(r) => match r.with_guessed_format() {
            Ok(r) => r,
            Err(err) => {
                warn!("Skipping unreadable image {}: {err}", path.display());
                return None;
            }
        },
        Err(err) => {
            warn!("Skipping unreadable image {}: {err}", path.display());
            return None;
        }
    };
    let mut decoder = match reader.into_decoder() {
        Ok(d) => d,
        Err(err) => {
            warn!("Skipping unreadable image {}: {err}", path.display());
            return None;
        }
    };
    let orient = image::ImageDecoder::orientation(&mut decoder)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut dyn_img = match image::DynamicImage::from_decoder(decoder) {
        Ok(i) => i,
        Err(err) => {
            warn!("Skipping unreadable image {}: {err}", path.display());
            return None;
        }
    };
    dyn_img.apply_orientation(orient);
    let img = dyn_img.into_rgba8();
    let (w, h) = img.dimensions();
    let resized = if w > limit || h > limit {
        let scale = f64::from(limit) / f64::from(w.max(h)).max(1.0);
        let nw = ((f64::from(w) * scale).round() as u32).max(1);
        let nh = ((f64::from(h) * scale).round() as u32).max(1);
        resize_rgba(&img, nw, nh, Resample::Lanczos)
    } else {
        img
    };
    let key = path.metadata().ok().map(|m| {
        let mtime = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        format!("{}:{}:{mtime}", path.display(), m.len())
    });
    Some(Arc::new(Source::new(
        resized,
        key,
        assets_dir.to_path_buf(),
    )))
}

/// Collect ordered image paths from explicit files or directories (`N.jpg` before `other.jpg`).
pub fn collect_input_paths(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for path in inputs {
        if path.is_dir() {
            let mut numbered: BTreeMap<u64, PathBuf> = BTreeMap::new();
            let mut others: Vec<PathBuf> = Vec::new();
            for entry in std::fs::read_dir(path)
                .with_context(|| format!("failed to read directory {}", path.display()))?
                .flatten()
            {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                    continue;
                }
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if !stem.is_empty()
                    && stem.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(num) = stem.parse::<u64>()
                {
                    numbered.insert(num, p);
                    continue;
                }
                others.push(p);
            }
            out.extend(numbered.into_values());
            others.sort_by(|a, b| {
                let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
                an.to_ascii_lowercase()
                    .cmp(&bn.to_ascii_lowercase())
                    .then_with(|| an.cmp(bn))
            });
            out.extend(others);
        } else if path.is_file() {
            out.push(path.clone());
        } else {
            bail!("Image path does not exist: {}", path.display());
        }
    }
    if out.is_empty() {
        bail!("No input images found; provide image files or a directory containing images");
    }
    Ok(out)
}

/// Load up to `count` pictures from explicit paths (or directory with `N.jpg` + `N.alt.jpg`
/// pairing) using Rayon parallel decoding and resizing.
pub fn load_pictures(
    inputs: &[PathBuf],
    count: usize,
    limit: u32,
    assets_dir: &Path,
) -> Result<Vec<Picture>> {
    faces::warmup_cascades(assets_dir);

    let entries: Vec<[Option<PathBuf>; 2]> = if inputs.len() == 1 && inputs[0].is_dir() {
        let mut numbered: BTreeMap<u64, [Option<PathBuf>; 2]> = BTreeMap::new();
        let mut others: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&inputs[0])
            .with_context(|| format!("failed to read directory {}", inputs[0].display()))?
            .flatten()
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !stem.is_empty()
                && stem.bytes().all(|b| b.is_ascii_digit())
                && let Ok(num) = stem.parse::<u64>()
            {
                numbered.entry(num).or_insert([None, None])[0] = Some(p);
                continue;
            }
            if let Some(num_str) = stem.strip_suffix(ALT_SUFFIX)
                && !num_str.is_empty()
                && num_str.bytes().all(|b| b.is_ascii_digit())
                && let Ok(num) = num_str.parse::<u64>()
            {
                numbered.entry(num).or_insert([None, None])[1] = Some(p);
                continue;
            }
            others.push(p);
        }
        others.sort();
        let mut list: Vec<[Option<PathBuf>; 2]> = numbered
            .into_values()
            .filter(|pair| pair[0].is_some())
            .collect();
        list.extend(others.into_iter().map(|p| [Some(p), None]));
        list
    } else {
        let paths = collect_input_paths(inputs)?;
        paths.into_iter().map(|p| [Some(p), None]).collect()
    };

    let selected: Vec<[Option<PathBuf>; 2]> = entries.into_iter().take(count.max(1)).collect();
    let pictures: Vec<Picture> = selected
        .into_par_iter()
        .filter_map(|pair| {
            let mut sources = Vec::new();
            for path_opt in pair.into_iter().flatten() {
                if let Some(src) = load_source(&path_opt, limit, assets_dir) {
                    sources.push(src);
                }
            }
            (!sources.is_empty()).then_some(Picture { sources })
        })
        .collect();

    if pictures.is_empty() {
        bail!("No valid readable input images found");
    }
    Ok(pictures)
}
