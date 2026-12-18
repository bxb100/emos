use std::path::PathBuf;

use anyhow::Context;
use clap::Args;
use clap::Parser;
use clap::Subcommand;

use crate::commands;

#[derive(Parser)]
#[command(
    name = "emos",
    subcommand_required = true,
    arg_required_else_help = true
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(name = "tmdb_scifi_media")]
    Scifi {
        #[arg(long = "flag")]
        should_download_posters: bool,
    },
    #[command(name = "watch_basic_genre")]
    Genre {
        #[arg(long, value_name = "genre")]
        genre: String,
        #[arg(long = "watch_id", value_name = "watch_id")]
        watch_id: String,
    },
    #[command(name = "trakt_auth")]
    Auth,
    #[command(name = "trakt_trending")]
    Trending {
        #[arg(long = "download_cover")]
        download_cover: bool,
    },
    #[command(name = "watch_hot_video")]
    Hot {
        #[arg(long = "douban_user_id", value_name = "douban_user_id")]
        douban_user_id: Option<String>,
    },
    #[command(name = "sync_video_list")]
    Sync,
    #[command(name = "tmdb_download_cover")]
    Covers {
        #[arg(long)]
        video: bool,
        #[arg(long = "id", value_name = "id", required = true)]
        tmdb_id: Vec<String>,
        #[arg(long, value_name = "namespace")]
        namespace: String,
    },
    #[command(name = "generate_cover")]
    GenerateCover(Box<GenerateCoverArgs>),
}

#[derive(Debug, Args)]
pub(crate) struct GenerateCoverArgs {
    /// Task name (input subdir and output filename prefix), e.g. scifi.
    pub(crate) namespace: Option<String>,
    /// Chinese title.
    pub(crate) zh: Option<String>,
    /// English title (optional; pass empty string to omit).
    #[arg(default_value = "")]
    pub(crate) en: String,
    /// Input image files or directories; defaults to data/covers/<namespace>.
    pub(crate) images: Vec<PathBuf>,
    /// Cover style index (1-16).
    #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u8).range(1..=16))]
    pub(crate) style: u8,
    /// Print all 16 styles and exit.
    #[arg(long = "list-styles")]
    pub(crate) list_styles: bool,
    /// Output directory; defaults to data/covers/.
    #[arg(long)]
    pub(crate) output: Option<PathBuf>,
    /// Static cover resolution preset (1080p, 720p, 480p, 360p).
    #[arg(long, default_value = "720p")]
    pub(crate) resolution: cover_gen::StaticResolution,
    /// Generate only a static PNG cover instead of an animated GIF.
    #[arg(long = "no-animation")]
    pub(crate) no_animation: bool,
    /// Animated format (`webp` or `gif`).
    #[arg(long, default_value = "webp")]
    pub(crate) format: cover_gen::AnimationFormat,
    /// Animated cover resolution (`WxH` e.g. `960x540`, or preset
    /// `360p`/`480p`/`540p`/`720p`/`1080p`).
    #[arg(long = "animation-resolution", default_value = "960x540")]
    pub(crate) animation_resolution: cover_gen::AnimationSize,
    /// Animation loop duration in seconds.
    #[arg(long = "animation-duration", default_value_t = 12.0)]
    pub(crate) animation_duration: f64,
    /// Animation frame rate.
    #[arg(long = "animation-fps", default_value_t = 15)]
    pub(crate) animation_fps: u32,
    /// Lossy WebP encoding quality (`1.0..=100.0`).
    #[arg(long = "webp-quality", default_value_t = 80.0)]
    pub(crate) webp_quality: f32,
    /// GIF color reduction level (off, medium, strong).
    #[arg(long = "reduce-colors", default_value = "medium")]
    pub(crate) reduce_colors: cover_gen::ReduceColors,
    /// Minimum rotated poster count for animated covers.
    #[arg(long = "image-count", default_value_t = 6)]
    pub(crate) image_count: usize,
    /// Global title font scale multiplier.
    #[arg(long = "font-scale", default_value_t = 1.0)]
    pub(crate) font_scale: f64,
    /// Custom primary (Chinese) title font path.
    #[arg(long = "zh-font")]
    pub(crate) zh_font: Option<PathBuf>,
    /// Custom secondary (English) title font path.
    #[arg(long = "en-font")]
    pub(crate) en_font: Option<PathBuf>,
    /// Backdrop blur radius.
    #[arg(long = "blur-size", default_value_t = 50.0)]
    pub(crate) blur_size: f64,
    /// Backdrop color mix ratio (0.0-1.0).
    #[arg(long = "color-ratio", default_value_t = 0.8)]
    pub(crate) color_ratio: f64,
    /// Custom assets directory containing fonts/ and cascades/.
    #[arg(long = "assets-dir")]
    pub(crate) assets_dir: Option<PathBuf>,
}

impl Cli {
    pub(crate) async fn run(self) {
        match self.command {
            Command::Scifi {
                should_download_posters,
            } => commands::generate_scifi_watchlist(should_download_posters)
                .await
                .context("tmdb_scifi_media"),
            Command::Genre { genre, watch_id } => commands::update_by_genre(genre, watch_id)
                .await
                .context("watch_basic_genre"),
            Command::Auth => commands::authorize_trakt().await.context("trakt_auth"),
            Command::Trending { download_cover } => {
                commands::generate_trending_watchlist(download_cover)
                    .await
                    .context("trakt_trending")
            }
            Command::Hot { douban_user_id } => commands::generate_hot_watchlist(douban_user_id)
                .await
                .context("watch_hot_video"),
            Command::Sync => commands::sync_videos().await.context("sync_video_list"),
            Command::Covers {
                video,
                tmdb_id,
                namespace,
            } => commands::download_covers(video, tmdb_id, namespace)
                .await
                .context("tmdb_download_cover"),
            Command::GenerateCover(args) => run_generate_cover(*args).context("generate_cover"),
        }
        .unwrap();
    }
}

fn run_generate_cover(args: GenerateCoverArgs) -> anyhow::Result<()> {
    if args.list_styles {
        println!("{}", cover_gen::format_style_list());
        return Ok(());
    }

    let namespace = args
        .namespace
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing required <NAMESPACE> argument"))?;
    let zh = args
        .zh
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing required <ZH> title argument"))?;

    let req = commands::GenerateCoverRequest {
        namespace,
        output: args.output,
        config: cover_gen::CoverConfig {
            style: args.style,
            title_zh: zh,
            title_en: args.en,
            inputs: args.images,
            static_resolution: args.resolution,
            animated: !args.no_animation,
            animation_format: args.format,
            animation_size: args.animation_resolution,
            animation_duration: args.animation_duration,
            animation_fps: args.animation_fps,
            webp_quality: args.webp_quality,
            reduce_colors: args.reduce_colors,
            image_count: args.image_count,
            font_scale: args.font_scale,
            zh_font: args.zh_font,
            en_font: args.en_font,
            blur_size: args.blur_size,
            color_ratio: args.color_ratio,
            assets_dir: args.assets_dir,
        },
    };
    commands::generate_cover(req)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn registered_commands_form_a_valid_cli() {
        Cli::command().debug_assert();
    }

    #[test]
    fn cover_command_parses_renamed_repeated_ids_and_flag() {
        let cli = Cli::try_parse_from([
            "emos",
            "tmdb_download_cover",
            "--video",
            "--id",
            "101",
            "--id",
            "202",
            "--namespace",
            "test",
        ])
        .unwrap();
        let Command::Covers {
            video,
            tmdb_id,
            namespace,
        } = cli.command
        else {
            panic!("expected cover command");
        };

        assert!(video);
        assert_eq!(tmdb_id, ["101", "202"]);
        assert_eq!(namespace, "test");
    }

    #[test]
    fn cover_command_requires_an_id() {
        let error = Cli::command()
            .try_get_matches_from(["emos", "tmdb_download_cover", "--namespace", "test"])
            .unwrap_err();

        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
    }

    #[test]
    fn hot_watchlist_accepts_an_optional_douban_user() {
        let cli = Cli::try_parse_from(["emos", "watch_hot_video"]).unwrap();
        let Command::Hot { douban_user_id } = cli.command else {
            panic!("expected hot watchlist command");
        };
        assert_eq!(douban_user_id, None);

        let cli =
            Cli::try_parse_from(["emos", "watch_hot_video", "--douban_user_id", "123"]).unwrap();
        let Command::Hot { douban_user_id } = cli.command else {
            panic!("expected hot watchlist command");
        };
        assert_eq!(douban_user_id.as_deref(), Some("123"));
    }

    #[test]
    fn generate_cover_parses_defaults_and_options() {
        let cli =
            Cli::try_parse_from(["emos", "generate_cover", "scifi", "科幻", "Sci-fi"]).unwrap();
        let Command::GenerateCover(args) = cli.command else {
            panic!("expected generate_cover command");
        };
        assert_eq!(args.namespace.as_deref(), Some("scifi"));
        assert_eq!(args.zh.as_deref(), Some("科幻"));
        assert_eq!(args.en, "Sci-fi");
        assert_eq!(args.style, 8);
        assert!(!args.no_animation);
        assert_eq!(args.format, cover_gen::AnimationFormat::Webp);
        assert_eq!(
            args.animation_resolution,
            cover_gen::AnimationSize(960, 540)
        );
        assert_eq!(args.webp_quality, 80.0);
        assert_eq!(args.animation_fps, 15);
        assert_eq!(args.animation_duration, 12.0);
        assert!(args.images.is_empty());

        let cli = Cli::try_parse_from(["emos", "generate_cover", "--list-styles"]).unwrap();
        let Command::GenerateCover(args) = cli.command else {
            panic!("expected generate_cover command");
        };
        assert!(args.list_styles);
        assert_eq!(args.namespace, None);

        let cli = Cli::try_parse_from([
            "emos",
            "generate_cover",
            "hot",
            "热门追更",
            "",
            "/tmp/a.jpg",
            "/tmp/b.png",
            "--no-animation",
            "--format",
            "gif",
            "--animation-resolution",
            "1280x720",
            "--style",
            "12",
            "--resolution",
            "1080p",
            "--reduce-colors",
            "strong",
        ])
        .unwrap();
        let Command::GenerateCover(args) = cli.command else {
            panic!("expected generate_cover command");
        };
        assert_eq!(args.style, 12);
        assert!(args.no_animation);
        assert_eq!(args.format, cover_gen::AnimationFormat::Gif);
        assert_eq!(
            args.animation_resolution,
            cover_gen::AnimationSize(1280, 720)
        );
        assert_eq!(args.resolution, cover_gen::StaticResolution::P1080);
        assert_eq!(args.reduce_colors, cover_gen::ReduceColors::Strong);
        assert_eq!(
            args.images,
            vec![PathBuf::from("/tmp/a.jpg"), PathBuf::from("/tmp/b.png")]
        );
    }
}
