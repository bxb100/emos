//! High-performance animated & static media library cover generator (16 styles).

mod canvas;
mod catalog;
mod color;
mod encode;
mod filter;
mod gfx;
mod manifest;
mod styles;
mod text;
mod vision;
mod warp;

use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
pub use catalog::STYLE_CATALOG;
pub use catalog::StyleInfo;
pub use catalog::style_info;
pub use manifest::MANIFEST_NAME;
pub use manifest::current_utc_date_tag;
pub use manifest::publish_cover;
use rayon::prelude::*;

/// Static PNG cover resolution presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaticResolution {
    P1080,
    #[default]
    P720,
    P480,
    P360,
}

impl StaticResolution {
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::P1080 => (1920, 1080),
            Self::P720 => (1280, 720),
            Self::P480 => (854, 480),
            Self::P360 => (640, 360),
        }
    }
}

impl FromStr for StaticResolution {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "1080p" => Ok(Self::P1080),
            "720p" => Ok(Self::P720),
            "480p" => Ok(Self::P480),
            "360p" => Ok(Self::P360),
            _ => Err(format!(
                "invalid resolution '{s}'; expected 1080p, 720p, 480p, or 360p"
            )),
        }
    }
}

impl fmt::Display for StaticResolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
        };
        f.write_str(label)
    }
}

/// Animated cover resolution (`width x height`), defaulting to `960x540`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationSize(pub u32, pub u32);

impl Default for AnimationSize {
    fn default() -> Self {
        Self(960, 540)
    }
}

impl AnimationSize {
    pub const fn dimensions(self) -> (u32, u32) {
        (self.0, self.1)
    }
}

impl FromStr for AnimationSize {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let norm = s.trim().to_ascii_lowercase();
        let (w, h) = match norm.as_str() {
            "360p" => (640, 360),
            "480p" => (854, 480),
            "540p" => (960, 540),
            "720p" => (1280, 720),
            "1080p" => (1920, 1080),
            _ => {
                let Some((ws, hs)) = norm.split_once('x') else {
                    return Err(format!(
                        "invalid animation resolution '{s}'; expected WxH (e.g. 960x540) or preset (360p/480p/540p/720p/1080p)"
                    ));
                };
                let w: u32 = ws
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid width in animation resolution '{s}'"))?;
                let h: u32 = hs
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid height in animation resolution '{s}'"))?;
                (w, h)
            }
        };
        if !(160..=1920).contains(&w) || !(90..=1080).contains(&h) {
            return Err(format!(
                "animation resolution {w}x{h} out of supported range (160..=1920 x 90..=1080)"
            ));
        }
        Ok(Self(w, h))
    }
}

impl fmt::Display for AnimationSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.0, self.1)
    }
}

/// Output container format for animated covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationFormat {
    #[default]
    Webp,
    Gif,
}

impl FromStr for AnimationFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "webp" => Ok(Self::Webp),
            "gif" => Ok(Self::Gif),
            _ => Err(format!(
                "invalid animation format '{s}'; expected webp or gif"
            )),
        }
    }
}

impl fmt::Display for AnimationFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Webp => "webp",
            Self::Gif => "gif",
        })
    }
}

/// GIF palette color reduction preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReduceColors {
    Off,
    #[default]
    Medium,
    Strong,
}

impl ReduceColors {
    pub const fn max_colors(self) -> u16 {
        match self {
            Self::Off => 256,
            Self::Medium => 192,
            Self::Strong => 96,
        }
    }
}

impl FromStr for ReduceColors {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "medium" => Ok(Self::Medium),
            "strong" => Ok(Self::Strong),
            _ => Err(format!(
                "invalid reduce-colors mode '{s}'; expected off, medium, or strong"
            )),
        }
    }
}

impl fmt::Display for ReduceColors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Off => "off",
            Self::Medium => "medium",
            Self::Strong => "strong",
        };
        f.write_str(label)
    }
}

/// Options controlling cover composition and encoding.
#[derive(Debug, Clone)]
pub struct CoverConfig {
    pub style: u8,
    pub title_zh: String,
    pub title_en: String,
    pub inputs: Vec<PathBuf>,
    pub static_resolution: StaticResolution,
    pub animated: bool,
    pub animation_format: AnimationFormat,
    pub animation_size: AnimationSize,
    pub animation_duration: f64,
    pub animation_fps: u32,
    pub webp_quality: f32,
    pub reduce_colors: ReduceColors,
    pub image_count: usize,
    pub font_scale: f64,
    pub zh_font: Option<PathBuf>,
    pub en_font: Option<PathBuf>,
    pub blur_size: f64,
    pub color_ratio: f64,
    pub assets_dir: Option<PathBuf>,
}

impl Default for CoverConfig {
    fn default() -> Self {
        Self {
            style: 8,
            title_zh: String::new(),
            title_en: String::new(),
            inputs: Vec::new(),
            static_resolution: StaticResolution::default(),
            animated: true,
            animation_format: AnimationFormat::default(),
            animation_size: AnimationSize::default(),
            animation_duration: 12.0,
            animation_fps: 15,
            webp_quality: 80.0,
            reduce_colors: ReduceColors::default(),
            image_count: 6,
            font_scale: 1.0,
            zh_font: None,
            en_font: None,
            blur_size: 50.0,
            color_ratio: 0.8,
            assets_dir: None,
        }
    }
}

/// Generated encoded cover payload.
#[derive(Debug, Clone)]
pub struct GeneratedCover {
    pub data: Vec<u8>,
    pub format: &'static str,
}

/// Format all 16 styles into a human-readable listing.
pub fn format_style_list() -> String {
    STYLE_CATALOG
        .iter()
        .map(|s| format!("{:2}  {}  {}（{}）", s.index, s.name, s.desc, s.motion))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ensure a task/namespace is a single safe directory/file stem component.
pub fn validate_namespace(namespace: &str) -> Result<()> {
    if namespace.is_empty()
        || namespace == "."
        || namespace == ".."
        || namespace.contains(['/', '\\'])
    {
        bail!("namespace must be a single valid name (got '{namespace}')");
    }
    Ok(())
}

fn validate_config(cfg: &CoverConfig) -> Result<()> {
    if !(1..=16).contains(&cfg.style) {
        bail!("style index must be within 1..=16 (got {})", cfg.style);
    }
    if cfg.title_zh.is_empty() {
        bail!("title_zh must not be empty");
    }
    if cfg.inputs.is_empty() {
        bail!("inputs must not be empty");
    }
    if !cfg.font_scale.is_finite() || cfg.font_scale <= 0.0 {
        bail!("font_scale must be a finite number > 0");
    }
    if !cfg.blur_size.is_finite() || cfg.blur_size < 0.0 {
        bail!("blur_size must be a finite number >= 0");
    }
    if !cfg.color_ratio.is_finite() || !(0.0..=1.0).contains(&cfg.color_ratio) {
        bail!("color_ratio must be within 0.0..=1.0");
    }
    if !cfg.animation_duration.is_finite() || cfg.animation_duration <= 0.0 {
        bail!("animation_duration must be a finite number > 0");
    }
    if cfg.animation_fps == 0 {
        bail!("animation_fps must be > 0");
    }
    if !cfg.webp_quality.is_finite() || !(1.0..=100.0).contains(&cfg.webp_quality) {
        bail!("webp_quality must be within 1.0..=100.0");
    }
    for font in [cfg.zh_font.as_deref(), cfg.en_font.as_deref()]
        .into_iter()
        .flatten()
    {
        if !font.is_file() {
            bail!("custom font file does not exist: {}", font.display());
        }
        text::load_font_file(font)
            .with_context(|| format!("invalid custom font file: {}", font.display()))?;
    }
    Ok(())
}

/// Generate a cover image (animated GIF or static PNG) in memory.
pub fn generate_cover(cfg: &CoverConfig) -> Result<GeneratedCover> {
    validate_config(cfg)?;
    let assets_dir = text::resolve_assets_dir(cfg.assets_dir.as_deref())?;
    let info = catalog::style_info(cfg.style);
    let fonts = text::title_fonts(
        &assets_dir,
        &cfg.title_zh,
        &info.ty,
        cfg.zh_font.as_deref(),
        cfg.en_font.as_deref(),
    )?;
    let spec = catalog::apply_scale(info.ty, cfg.font_scale as f32);
    let display = text::display_font(&assets_dir, info)?;

    let size = if cfg.animated {
        cfg.animation_size.dimensions()
    } else {
        cfg.static_resolution.dimensions()
    };
    let max_dim = size.0.max(size.1) as f64;
    let limit = if cfg.animated {
        (max_dim * 1.6).round() as u32
    } else {
        (max_dim * 1.4).round() as u32
    }
    .max(vision::faces::DETECT_SIZE);

    let count = if cfg.animated {
        info.slots.max(cfg.image_count)
    } else {
        info.slots
    };

    let pictures = vision::load_pictures(&cfg.inputs, count, limit, &assets_dir)?;

    // Pre-warm face detection concurrently across all loaded materials so framing & eye selection
    // hit populated `OnceLock` caches during style setup.
    pictures.par_iter().for_each(|pic| {
        for src in &pic.sources {
            let _ = src.heads();
        }
    });

    let tint = pictures[0].main().extract_tint();
    let ctx = styles::CoverContext::new(
        size,
        pictures,
        (cfg.title_zh.clone(), cfg.title_en.clone()),
        fonts,
        spec,
        info.accent,
        tint,
        cfg.blur_size,
        cfg.color_ratio,
        cfg.animated,
        display,
    );

    let cover = styles::build_cover(cfg.style, ctx)?;

    if !cfg.animated {
        let img = cover.frame(0.0);
        let data = encode::encode_png(&img)?;
        return Ok(GeneratedCover {
            data,
            format: "png",
        });
    }

    match cfg.animation_format {
        AnimationFormat::Webp => {
            let data = encode::encode_webp(
                cover.as_ref(),
                cfg.animation_duration,
                cfg.animation_fps,
                cfg.webp_quality,
            )?;
            Ok(GeneratedCover {
                data,
                format: "webp",
            })
        }
        AnimationFormat::Gif => {
            let data = encode::encode_gif(
                cover.as_ref(),
                cfg.animation_duration,
                cfg.animation_fps,
                cfg.reduce_colors.max_colors(),
            )?;
            Ok(GeneratedCover {
                data,
                format: "gif",
            })
        }
    }
}

/// Generate a cover image, write `<namespace>-<yyMMdd>.<ext>`, update `manifest.json`,
/// and prune older covers while retaining the previous generation.
pub fn generate_and_publish(
    namespace: &str,
    output_dir: &Path,
    cfg: &CoverConfig,
) -> Result<PathBuf> {
    validate_namespace(namespace)?;
    let cover = generate_cover(cfg)?;
    manifest::publish_cover(output_dir, namespace, &cover.data, cover.format, None)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::ImageDecoder;
    use image::ImageFormat;
    use image::Rgba;
    use image::RgbaImage;
    use tempfile::TempDir;

    use super::*;

    fn create_sample_posters(dir: &Path, n: usize) -> Vec<PathBuf> {
        let colors = [
            [180, 60, 70],
            [60, 140, 190],
            [70, 175, 115],
            [210, 155, 70],
            [145, 90, 185],
            [50, 165, 170],
        ];
        let mut paths = Vec::with_capacity(n);
        for i in 0..n {
            let mut img = RgbaImage::new(120, 180);
            let base = colors[i % colors.len()];
            for (x, y, px) in img.enumerate_pixels_mut() {
                let r = ((u32::from(base[0]) + x / 3) % 256) as u8;
                let g = ((u32::from(base[1]) + y / 4) % 256) as u8;
                let b = base[2];
                *px = Rgba([r, g, b, 255]);
            }
            let path = dir.join(format!("{}.png", i + 1));
            img.save(&path).unwrap();
            paths.push(path);
        }
        paths
    }

    #[test]
    fn all_sixteen_styles_render_valid_png() {
        let tmp = TempDir::new().unwrap();
        let _ = create_sample_posters(tmp.path(), 6);

        for style in 1..=16 {
            let cfg = CoverConfig {
                style,
                title_zh: "科幻精选".into(),
                title_en: "Sci-fi".into(),
                inputs: vec![tmp.path().to_path_buf()],
                static_resolution: StaticResolution::P360,
                animated: false,
                ..CoverConfig::default()
            };
            let out = generate_cover(&cfg)
                .unwrap_or_else(|err| panic!("style {style} static cover failed: {err:#}"));
            assert_eq!(out.format, "png");
            let decoder = image::codecs::png::PngDecoder::new(Cursor::new(&out.data)).unwrap();
            assert_eq!(decoder.dimensions(), (640, 360), "style {style} PNG size");
        }
    }

    #[test]
    fn style_eight_renders_valid_animated_gif() {
        let tmp = TempDir::new().unwrap();
        let _ = create_sample_posters(tmp.path(), 4);
        let cfg = CoverConfig {
            style: 8,
            title_zh: "热门追更".into(),
            title_en: "Hot".into(),
            inputs: vec![tmp.path().to_path_buf()],
            animated: true,
            animation_format: AnimationFormat::Gif,
            animation_size: AnimationSize(320, 180),
            animation_duration: 2.0,
            animation_fps: 5,
            reduce_colors: ReduceColors::Strong,
            image_count: 4,
            ..CoverConfig::default()
        };
        let out = generate_cover(&cfg).unwrap();
        assert_eq!(out.format, "gif");
        assert_eq!(image::guess_format(&out.data).unwrap(), ImageFormat::Gif);

        let mut dec = gif::DecodeOptions::new();
        dec.set_color_output(gif::ColorOutput::RGBA);
        let mut reader = dec.read_info(Cursor::new(&out.data)).unwrap();
        assert_eq!(reader.width(), 320);
        assert_eq!(reader.height(), 180);
        let mut frames = 0usize;
        while reader.read_next_frame().unwrap().is_some() {
            frames += 1;
        }
        assert!(frames >= 2, "expected multiple GIF frames, got {frames}");
    }

    #[test]
    fn style_eight_renders_valid_animated_webp() {
        let tmp = TempDir::new().unwrap();
        let _ = create_sample_posters(tmp.path(), 4);
        let cfg = CoverConfig {
            style: 8,
            title_zh: "科幻".into(),
            title_en: "Sci-fi".into(),
            inputs: vec![tmp.path().to_path_buf()],
            animated: true,
            animation_format: AnimationFormat::Webp,
            animation_size: AnimationSize(320, 180),
            animation_duration: 2.0,
            animation_fps: 5,
            image_count: 4,
            ..CoverConfig::default()
        };
        let out = generate_cover(&cfg).unwrap();
        assert_eq!(out.format, "webp");
        assert_eq!(image::guess_format(&out.data).unwrap(), ImageFormat::WebP);

        let decoder = webp_animation::Decoder::new(&out.data).unwrap();
        let mut frames = 0usize;
        for frame in decoder.into_iter() {
            assert_eq!(frame.dimensions(), (320, 180));
            frames += 1;
        }
        assert!(frames >= 2, "expected multiple WebP frames, got {frames}");
    }

    #[test]
    fn validates_config_and_namespace_rejecting_bad_inputs() {
        let tmp = TempDir::new().unwrap();
        let _ = create_sample_posters(tmp.path(), 2);

        let base = CoverConfig {
            title_zh: "测试".into(),
            inputs: vec![tmp.path().to_path_buf()],
            ..CoverConfig::default()
        };

        assert!(validate_namespace("../escape").is_err());
        assert!(validate_namespace("").is_err());
        assert!(validate_namespace("a/b").is_err());
        assert!(validate_namespace("scifi").is_ok());

        let mut bad = base.clone();
        bad.font_scale = 0.0;
        assert!(generate_cover(&bad).is_err());

        let mut bad = base.clone();
        bad.color_ratio = 1.5;
        assert!(generate_cover(&bad).is_err());

        let mut bad = base.clone();
        bad.blur_size = -1.0;
        assert!(generate_cover(&bad).is_err());

        let mut bad = base;
        bad.style = 17;
        assert!(generate_cover(&bad).is_err());
    }
}
