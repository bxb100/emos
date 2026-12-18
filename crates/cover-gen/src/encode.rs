//! PNG, animated GIF, and animated WebP encoding with parallel frame rendering and deduplication.

use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use image::ColorType;
use image::ImageEncoder;
use image::RgbImage;
use image::RgbaImage;
use image::codecs::png::CompressionType;
use image::codecs::png::FilterType;
use image::codecs::png::PngEncoder;
use quantette::ImageRef;
use quantette::PaletteSize;
use quantette::Pipeline;
use quantette::QuantizeMethod;
use rayon::prelude::*;
use webp_animation::AnimParams;
use webp_animation::ColorMode;
use webp_animation::Encoder as WebpEncoder;
use webp_animation::EncoderOptions;
use webp_animation::EncodingConfig;
use webp_animation::EncodingType;
use webp_animation::LossyEncodingConfig;

use crate::styles::Cover;

fn rgba_to_rgb_bytes(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in img.as_raw().as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    rgb
}

struct TimelineFrames {
    width: u32,
    height: u32,
    /// Unique rendered RGB24 frames indexed by `job_idx`.
    unique_rgb: Vec<Vec<u8>>,
    /// Collapsed sequence `(job_idx, duration_sec)` skipping consecutive identical frames.
    kept: Vec<(usize, f64)>,
    used_jobs: Vec<bool>,
}

fn render_timeline(cover: &dyn Cover, duration: f64, fps: u32) -> Result<TimelineFrames> {
    let safe_fps = fps.max(1);
    let safe_duration = duration.max(1.0);
    let total = ((f64::from(safe_fps) * safe_duration).round() as usize).max(2);
    let step = safe_duration / total as f64;

    // 1. Plan unique render jobs via optional `Cover::state_key`.
    let mut job_phases: Vec<f64> = Vec::with_capacity(total);
    let mut state_map: HashMap<u64, usize> = HashMap::new();
    let mut frame_to_job: Vec<usize> = Vec::with_capacity(total);

    for i in 0..total {
        let phase = i as f64 / total as f64;
        if let Some(key) = cover.state_key(phase) {
            let job_idx = *state_map.entry(key).or_insert_with(|| {
                let id = job_phases.len();
                job_phases.push(phase);
                id
            });
            frame_to_job.push(job_idx);
        } else {
            let id = job_phases.len();
            job_phases.push(phase);
            frame_to_job.push(id);
        }
    }

    // 2. Render each unique job in parallel and extract RGB bytes immediately.
    let rendered: Vec<(u32, u32, Vec<u8>)> = job_phases
        .into_par_iter()
        .map(|phase| {
            let rgba = cover.frame(phase);
            let (w, h) = rgba.dimensions();
            (w, h, rgba_to_rgb_bytes(&rgba))
        })
        .collect();

    let (width, height) = rendered
        .first()
        .map(|(w, h, _)| (*w, *h))
        .context("cover animation has zero frames")?;
    if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        bail!("invalid animation frame dimensions: {width}x{height}");
    }

    let unique_rgb: Vec<Vec<u8>> = rendered.into_iter().map(|(_, _, rgb)| rgb).collect();

    // 3. Collapse consecutive identical frames and track which unique jobs actually appear.
    let mut kept: Vec<(usize, f64)> = Vec::with_capacity(total);
    let mut prev_job: Option<usize> = None;
    for &job_idx in &frame_to_job {
        let same_as_prev = match prev_job {
            Some(prev) if prev == job_idx => true,
            Some(prev) => unique_rgb[prev] == unique_rgb[job_idx],
            None => false,
        };
        if same_as_prev {
            if let Some(last) = kept.last_mut() {
                last.1 += step;
            }
        } else {
            kept.push((job_idx, step));
            prev_job = Some(job_idx);
        }
    }

    let mut used_jobs: Vec<bool> = vec![false; unique_rgb.len()];
    for &(job_idx, _) in &kept {
        used_jobs[job_idx] = true;
    }

    Ok(TimelineFrames {
        width,
        height,
        unique_rgb,
        kept,
        used_jobs,
    })
}

/// Encode an `RgbaImage` as an RGB PNG byte buffer (matching Pillow `convert("RGB")`).
pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let rgb = rgba_to_rgb_bytes(img);
    let mut out = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Default, FilterType::Adaptive);
    encoder
        .write_image(&rgb, w, h, ColorType::Rgb8.into())
        .context("failed to encode PNG cover")?;
    Ok(out)
}

fn quantize_rgb_frame(rgb: Vec<u8>, w: u32, h: u32, max_colors: u16) -> Result<(Vec<u8>, Vec<u8>)> {
    let rgb_img = RgbImage::from_raw(w, h, rgb)
        .context("internal RGB buffer size mismatch during quantization")?;
    let img_ref = ImageRef::try_from(&rgb_img)
        .map_err(|err| anyhow::anyhow!("image too large for quantizer: {err}"))?;
    let palette_size = PaletteSize::from_u16_clamped(max_colors.max(2));
    let indexed = Pipeline::new()
        .palette_size(palette_size)
        .ditherer(None)
        .quantize_method(QuantizeMethod::Wu)
        .input_image(img_ref)
        .output_srgb8_indexed_image();

    let (palette_srgb, indices) = indexed.into_parts();
    let mut palette = Vec::with_capacity(palette_srgb.len() * 3);
    for c in palette_srgb {
        palette.push(c.red);
        palette.push(c.green);
        palette.push(c.blue);
    }
    Ok((palette, indices))
}

/// Render all timeline frames in parallel, deduplicate identical frames, quantize per-frame
/// palettes without dithering via Wu quantization, and stream into an infinite-loop GIF.
pub fn encode_gif(cover: &dyn Cover, duration: f64, fps: u32, max_colors: u16) -> Result<Vec<u8>> {
    let timeline = render_timeline(cover, duration, fps)?;

    // Quantize every used unique job in parallel.
    type PaletteEntry = (Vec<u8>, Vec<u8>);
    let quantized: Vec<Option<Result<PaletteEntry>>> = timeline
        .unique_rgb
        .into_par_iter()
        .enumerate()
        .map(|(idx, rgb)| {
            if timeline.used_jobs[idx] {
                Some(quantize_rgb_frame(
                    rgb,
                    timeline.width,
                    timeline.height,
                    max_colors,
                ))
            } else {
                None
            }
        })
        .collect();

    let mut job_palettes: Vec<Option<(Vec<u8>, Vec<u8>)>> = Vec::with_capacity(quantized.len());
    for entry in quantized {
        job_palettes.push(match entry {
            Some(res) => Some(res?),
            None => None,
        });
    }

    // Encode local-palette GIF frames with accumulated centisecond timing.
    let mut out = Vec::new();
    {
        let mut encoder =
            gif::Encoder::new(&mut out, timeline.width as u16, timeline.height as u16, &[])
                .context("failed to initialize GIF encoder")?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .context("failed to configure GIF repeat")?;

        let mut acc_cs = 0.0f64;
        let mut written_cs: u64 = 0;
        for (job_idx, dur_sec) in timeline.kept {
            acc_cs += dur_sec * 100.0;
            let target_cs = acc_cs.round() as u64;
            let delta = target_cs.saturating_sub(written_cs).max(2);
            written_cs += delta;
            let delay = delta.min(u64::from(u16::MAX)) as u16;

            let (palette, indices) = job_palettes[job_idx]
                .as_ref()
                .context("missing quantized frame buffer")?;
            let frame = gif::Frame {
                width: timeline.width as u16,
                height: timeline.height as u16,
                delay,
                dispose: gif::DisposalMethod::Any,
                transparent: None,
                needs_user_input: false,
                top: 0,
                left: 0,
                interlaced: false,
                palette: Some(palette.clone()),
                buffer: Cow::Borrowed(indices),
            };
            encoder
                .write_frame(&frame)
                .context("failed to write GIF frame")?;
        }
    }

    Ok(out)
}

/// Render all timeline frames in parallel, collapse identical frames, and encode as a
/// full-color lossy infinite-loop Animated WebP.
pub fn encode_webp(cover: &dyn Cover, duration: f64, fps: u32, quality: f32) -> Result<Vec<u8>> {
    let timeline = render_timeline(cover, duration, fps)?;

    let lossy = LossyEncodingConfig {
        segments: 2,
        ..LossyEncodingConfig::default()
    };
    let options = EncoderOptions {
        anim_params: AnimParams { loop_count: 0 },
        minimize_size: false,
        kmin: 9,
        kmax: 17,
        allow_mixed: false,
        color_mode: ColorMode::Rgb,
        encoding_config: Some(EncodingConfig {
            encoding_type: EncodingType::Lossy(lossy),
            quality: quality.clamp(1.0, 100.0),
            method: 4,
        }),
        ..EncoderOptions::default()
    };

    let mut encoder = WebpEncoder::new_with_options((timeline.width, timeline.height), options)
        .map_err(|err| anyhow::anyhow!("failed to initialize WebP animation encoder: {err}"))?;

    let mut acc_ms = 0.0f64;
    let mut current_ts_ms: i32 = 0;
    for (job_idx, dur_sec) in timeline.kept {
        let rgb = &timeline.unique_rgb[job_idx];
        encoder.add_frame(rgb, current_ts_ms).map_err(|err| {
            anyhow::anyhow!("failed to encode WebP frame at {current_ts_ms}ms: {err}")
        })?;
        acc_ms += dur_sec * 1000.0;
        let next_ts_ms = (acc_ms.round() as i32).max(current_ts_ms + 1);
        current_ts_ms = next_ts_ms;
    }

    let final_ts_ms = (acc_ms.round() as i32).max(current_ts_ms);
    let data = encoder
        .finalize(final_ts_ms)
        .map_err(|err| anyhow::anyhow!("failed to finalize WebP animation: {err}"))?;
    Ok(data.to_vec())
}
