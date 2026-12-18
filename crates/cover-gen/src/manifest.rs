//! Cover publishing and root `manifest.json` management with rolling pruning.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use jiff::Timestamp;
use tracing::info;
use tracing::warn;

/// Root manifest filename written alongside generated covers.
pub const MANIFEST_NAME: &str = "manifest.json";

const COVER_EXTENSIONS: &[&str] = &["png", "gif", "webp", "jpg", "jpeg"];

fn read_manifest(manifest_path: &Path) -> BTreeMap<String, String> {
    if !manifest_path.exists() {
        return BTreeMap::new();
    }
    let bytes = match fs::read(manifest_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!("Failed to read manifest {manifest_path:?}, resetting: {err}");
            return BTreeMap::new();
        }
    };
    match serde_json::from_slice::<BTreeMap<String, String>>(&bytes) {
        Ok(map) => map,
        Err(err) => {
            warn!("Manifest {manifest_path:?} is invalid, resetting: {err}");
            BTreeMap::new()
        }
    }
}

/// Parse `<task>.<ext>` or `<task>-<yyMMdd>.<ext>` and return `Some(Some("yyMMdd"))`
/// for dated covers or `Some(None)` for legacy un-dated covers.
fn parse_task_cover_filename(filename: &str, task: &str) -> Option<Option<String>> {
    let rest = filename.strip_prefix(task)?;
    let (date_part, ext_part) = if let Some(after_dash) = rest.strip_prefix('-') {
        let (date, ext) = after_dash.split_once('.')?;
        if date.len() != 6 || !date.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (Some(date.to_string()), ext)
    } else {
        (None, rest.strip_prefix('.')?)
    };

    let ext_lower = ext_part.to_ascii_lowercase();
    COVER_EXTENSIONS
        .contains(&ext_lower.as_str())
        .then_some(date_part)
}

fn prune_old_covers(
    output_dir: &Path,
    task: &str,
    current_name: &str,
    prev_from_manifest: Option<&str>,
) {
    let Ok(entries) = fs::read_dir(output_dir) else {
        return;
    };

    let mut others: Vec<(PathBuf, Option<String>)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == current_name {
            continue;
        }
        if let Some(date_opt) = parse_task_cover_filename(name, task) {
            others.push((path, date_opt));
        }
    }

    if others.is_empty() {
        return;
    }

    let other_names: HashSet<&str> = others
        .iter()
        .filter_map(|(p, _)| p.file_name()?.to_str())
        .collect();

    let keep_name: String = match prev_from_manifest {
        Some(prev) if other_names.contains(prev) => prev.to_string(),
        _ => {
            // Prefer dated files over legacy un-dated ones, then newest date / mtime / name.
            let (keep_path, _) = others
                .iter()
                .max_by(|(pa, da), (pb, db)| {
                    let has_da = u8::from(da.is_some());
                    let has_db = u8::from(db.is_some());
                    let mtime_a = pa.metadata().and_then(|m| m.modified()).ok();
                    let mtime_b = pb.metadata().and_then(|m| m.modified()).ok();
                    (has_da, da.as_deref().unwrap_or(""), mtime_a, pa.file_name()).cmp(&(
                        has_db,
                        db.as_deref().unwrap_or(""),
                        mtime_b,
                        pb.file_name(),
                    ))
                })
                .expect("others is non-empty");
            keep_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string()
        }
    };

    for (path, _) in others {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name != keep_name {
            if let Err(err) = fs::remove_file(&path) {
                warn!("Failed to remove old cover {path:?}: {err}");
            } else {
                info!("Removed old cover: {}", path.display());
            }
        }
    }
}

/// Format current UTC date as `yyMMdd`.
pub fn current_utc_date_tag() -> String {
    let dt = Timestamp::now().to_zoned_datetime(jiff::tz::get!("UTC"));
    format!("{:02}{:02}{:02}", dt.year() % 100, dt.month(), dt.day())
}

/// Write `<task>-<yyMMdd>.<ext>`, update `manifest.json` (`task -> filename`),
/// and prune older covers while retaining the previous one.
pub fn publish_cover(
    output_dir: &Path,
    task: &str,
    data: &[u8],
    format_ext: &str,
    date_tag: Option<&str>,
) -> Result<PathBuf> {
    fs::create_dir_all(output_dir)
        .with_context(|| format!("failed to create output directory {}", output_dir.display()))?;

    let resolved_date = match date_tag {
        Some(tag) => tag.to_string(),
        None => current_utc_date_tag(),
    };
    let ext = format_ext.trim_start_matches('.').to_ascii_lowercase();
    let filename = format!("{task}-{resolved_date}.{ext}");

    let manifest_path = output_dir.join(MANIFEST_NAME);
    let mut existing = read_manifest(&manifest_path);
    let prev_from_manifest = existing
        .get(task)
        .and_then(|v| v.rsplit('/').next())
        .map(str::to_string);

    let cover_path = output_dir.join(&filename);
    fs::write(&cover_path, data)
        .with_context(|| format!("failed to write cover {}", cover_path.display()))?;

    existing.insert(task.to_string(), filename.clone());
    let mut json = serde_json::to_string_pretty(&existing)?;
    json.push('\n');
    fs::write(&manifest_path, json)
        .with_context(|| format!("failed to write manifest {}", manifest_path.display()))?;

    prune_old_covers(output_dir, task, &filename, prev_from_manifest.as_deref());
    Ok(cover_path)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn read_json(dir: &Path) -> BTreeMap<String, String> {
        let text = fs::read_to_string(dir.join(MANIFEST_NAME)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn legacy_migration_same_day_rerun_and_rolling_pruning() {
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        let legacy = out.join("hot.png");
        fs::write(&legacy, b"legacy-png").unwrap();

        let first = publish_cover(out, "hot", b"gif-1", "gif", Some("261219")).unwrap();
        assert_eq!(first, out.join("hot-261219.gif"));
        assert!(first.is_file());
        assert!(legacy.is_file());
        assert_eq!(read_json(out)["hot"], "hot-261219.gif");

        let rerun = publish_cover(out, "hot", b"gif-1b", "gif", Some("261219")).unwrap();
        assert_eq!(fs::read(&rerun).unwrap(), b"gif-1b");
        assert!(legacy.is_file());

        let second = publish_cover(out, "hot", b"gif-2", "gif", Some("261226")).unwrap();
        assert!(second.is_file());
        assert!(first.is_file());
        assert!(!legacy.exists());
        assert_eq!(read_json(out)["hot"], "hot-261226.gif");

        let third = publish_cover(out, "hot", b"gif-3", "gif", Some("270102")).unwrap();
        assert!(third.is_file());
        assert!(second.is_file());
        assert!(!first.exists());
        assert_eq!(read_json(out)["hot"], "hot-270102.gif");
    }

    #[test]
    fn format_change_across_runs_retains_previous_extension() {
        let dir = TempDir::new().unwrap();
        let out = dir.path();

        let first = publish_cover(out, "scifi", b"gif-1", "gif", Some("261219")).unwrap();
        let second = publish_cover(out, "scifi", b"png-2", "png", Some("261226")).unwrap();
        assert!(first.is_file());
        assert!(second.is_file());

        let third = publish_cover(out, "scifi", b"webp-3", "webp", Some("270102")).unwrap();
        assert!(third.is_file());
        assert!(second.is_file());
        assert!(!first.exists());
        assert_eq!(read_json(out)["scifi"], "scifi-270102.webp");
    }

    #[test]
    fn multiple_tasks_and_unrelated_files_are_isolated() {
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        let unrelated = out.join("tmdb_hot.jpg");
        fs::write(&unrelated, b"keep-me").unwrap();
        fs::write(out.join("hot.png"), b"legacy-hot").unwrap();

        publish_cover(out, "hot", b"hot-1", "gif", Some("261219")).unwrap();
        publish_cover(out, "scifi", b"scifi-1", "gif", Some("261219")).unwrap();
        publish_cover(out, "trakt", b"trakt-1", "gif", Some("261219")).unwrap();
        publish_cover(out, "hot", b"hot-2", "gif", Some("261226")).unwrap();

        assert!(unrelated.is_file());
        assert!(!out.join("hot.png").exists());
        assert!(out.join("hot-261219.gif").is_file());
        assert!(out.join("hot-261226.gif").is_file());
        assert!(out.join("scifi-261219.gif").is_file());
        assert!(out.join("trakt-261219.gif").is_file());
        let manifest = read_json(out);
        assert_eq!(
            manifest.get("hot").map(String::as_str),
            Some("hot-261226.gif")
        );
        assert_eq!(
            manifest.get("scifi").map(String::as_str),
            Some("scifi-261219.gif")
        );
        assert_eq!(
            manifest.get("trakt").map(String::as_str),
            Some("trakt-261219.gif")
        );
    }

    #[test]
    fn multiple_stale_files_pruned_down_to_previous_and_current() {
        let dir = TempDir::new().unwrap();
        let out = dir.path();
        fs::write(out.join("hot.png"), b"legacy").unwrap();
        fs::write(out.join("hot-261205.gif"), b"older").unwrap();
        fs::write(out.join("hot-261212.gif"), b"previous").unwrap();

        publish_cover(out, "hot", b"current", "gif", Some("261219")).unwrap();

        assert!(!out.join("hot.png").exists());
        assert!(!out.join("hot-261205.gif").exists());
        assert!(out.join("hot-261212.gif").is_file());
        assert!(out.join("hot-261219.gif").is_file());
    }
}
