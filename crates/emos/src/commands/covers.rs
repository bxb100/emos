use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use futures_util::future::join_all;
use tmdb_client::Client as TmdbClient;
use tracing::info;

use crate::files::download_cover_images;
use crate::files::workspace_root;
use crate::watchlist::MediaType;
use crate::watchlist::WatchlistVideo;

const MAX_POSTERS: usize = 10;
const COVER_MEDIA_BASE: &str =
    "https://media.githubusercontent.com/media/bxb100/emos/refs/heads/main/data/covers";

pub(crate) fn cover_url(namespace: &str) -> String {
    resolve_cover_url(&workspace_root().join("data/covers"), namespace)
}

/// Resolve the cover URL from `data/covers/manifest.json`, falling back to the legacy PNG URL.
fn resolve_cover_url(covers: &Path, namespace: &str) -> String {
    if let Ok(payload) = fs::read(covers.join("manifest.json"))
        && let Ok(manifest) = serde_json::from_slice::<BTreeMap<String, String>>(&payload)
        && let Some(file) = manifest.get(namespace)
        && !file.is_empty()
        && !file.contains(['/', '\\'])
        && covers.join(file).is_file()
    {
        return format!("{COVER_MEDIA_BASE}/{file}");
    }
    format!("{COVER_MEDIA_BASE}/{namespace}.png")
}

#[derive(Debug, PartialEq, Eq)]
struct CoverCandidate {
    is_movie: bool,
    tmdb_id: String,
}

pub(crate) struct GenerateCoverRequest {
    pub(crate) namespace: String,
    pub(crate) output: Option<PathBuf>,
    pub(crate) config: cover_gen::CoverConfig,
}

pub(crate) fn generate_cover(mut req: GenerateCoverRequest) -> Result<()> {
    let base_covers_dir = default_covers_dir();
    if req.config.inputs.is_empty() {
        req.config.inputs = vec![base_covers_dir.join(&req.namespace)];
    }
    let output_dir = req.output.unwrap_or(base_covers_dir);

    let path = cover_gen::generate_and_publish(&req.namespace, &output_dir, &req.config)?;
    println!("{}", path.display());
    Ok(())
}

fn default_covers_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let local = cwd.join("data/covers");
        if local.is_dir() {
            return local;
        }
    }
    workspace_root().join("data/covers")
}

pub(crate) async fn download_covers(
    video: bool,
    tmdb_id: Vec<String>,
    namespace: String,
) -> Result<()> {
    let candidates = tmdb_id
        .into_iter()
        .map(|tmdb_id| CoverCandidate {
            is_movie: video,
            tmdb_id,
        })
        .collect();

    download_candidates(candidates, &namespace).await
}

pub(super) async fn download_watchlist_posters(
    media: &[WatchlistVideo],
    namespace: &str,
) -> Result<()> {
    download_candidates(media_cover_candidates(media), namespace).await
}

fn media_cover_candidates(media: &[WatchlistVideo]) -> Vec<CoverCandidate> {
    media
        .iter()
        .take(MAX_POSTERS)
        .map(|media| CoverCandidate {
            is_movie: media.tmdb_type == MediaType::Movie,
            tmdb_id: media.tmdb_id.to_string(),
        })
        .collect()
}

async fn download_candidates(candidates: Vec<CoverCandidate>, namespace: &str) -> Result<()> {
    let api = TmdbClient::from_env()?;

    let dest_dir = workspace_root().join("data/covers").join(namespace);
    std::fs::create_dir_all(&dest_dir)?;

    let data = candidates
        .into_iter()
        .map(|candidate| {
            let api = &api;
            async move {
                if candidate.is_movie {
                    let movie = api.get_movie(&candidate.tmdb_id).await?;
                    info!("Found movie: {} (id: {})", movie.title, movie.id);
                    Ok::<Option<String>, anyhow::Error>(movie.poster_path)
                } else {
                    let tv = api.get_tv(&candidate.tmdb_id).await?;
                    info!("Found TV: {} (id: {})", tv.name, tv.id);
                    Ok::<Option<String>, anyhow::Error>(tv.poster_path)
                }
            }
        })
        .collect::<Vec<_>>();

    let posters = join_all(data)
        .await
        .into_iter()
        .filter_map(Result::ok)
        .flatten()
        .map(|p| format!("{}{}", tmdb_client::IMAGE_BASE_URL, p))
        .collect::<Vec<_>>();
    let poster_count = posters.len();

    download_cover_images(posters, &dest_dir, true).await?;

    info!("Downloaded {poster_count} posters to {dest_dir:?}");

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_url_reads_root_manifest_with_legacy_fallback() {
        let covers = tempfile::tempdir().unwrap();
        let legacy = format!("{COVER_MEDIA_BASE}/hot.png");
        let url = |ns: &str| resolve_cover_url(covers.path(), ns);

        // Missing manifest falls back to legacy PNG URL.
        assert_eq!(url("hot"), legacy);

        // Manifest entry pointing to a non-existent file falls back to legacy URL.
        let manifest = covers.path().join("manifest.json");
        fs::write(&manifest, r#"{"hot":"hot-261219.gif"}"#).unwrap();
        assert_eq!(url("hot"), legacy);

        // Existing dated file returns assembled media URL; missing task falls back.
        fs::write(covers.path().join("hot-261219.gif"), b"gif").unwrap();
        assert_eq!(url("hot"), format!("{COVER_MEDIA_BASE}/hot-261219.gif"));
        assert_eq!(url("scifi"), format!("{COVER_MEDIA_BASE}/scifi.png"));

        // Path separators or traversal are rejected and fall back to legacy URL.
        fs::write(covers.path().join("hot.png"), b"legacy").unwrap();
        fs::write(&manifest, r#"{"hot":"../hot.png"}"#).unwrap();
        assert_eq!(url("hot"), legacy);
        fs::write(&manifest, r#"{"hot":"sub/hot-261219.gif"}"#).unwrap();
        assert_eq!(url("hot"), legacy);

        // Empty filename falls back to legacy URL.
        fs::write(&manifest, r#"{"hot":""}"#).unwrap();
        assert_eq!(url("hot"), legacy);

        // Malformed JSON falls back to legacy URL.
        fs::write(&manifest, b"{").unwrap();
        assert_eq!(url("hot"), legacy);
    }

    #[test]
    fn trakt_cover_candidates_preserve_mixed_rank_and_cap_at_ten() {
        let media = (0..12)
            .map(|rank| WatchlistVideo {
                tmdb_id: 100 + rank,
                tmdb_type: if rank % 2 == 0 {
                    MediaType::Movie
                } else {
                    MediaType::Tv
                },
                title: format!("Item {rank}"),
                sort: (rank as i64 + 1).into(),
            })
            .collect::<Vec<_>>();

        let candidates = media_cover_candidates(&media);

        assert_eq!(candidates.len(), MAX_POSTERS);
        assert_eq!(
            candidates,
            (0..10)
                .map(|rank| CoverCandidate {
                    is_movie: rank % 2 == 0,
                    tmdb_id: (100 + rank).to_string(),
                })
                .collect::<Vec<_>>()
        );
    }
}
