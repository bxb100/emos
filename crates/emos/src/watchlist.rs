use jiff::Timestamp;
use serde::Deserialize;
use serde::Serialize;

use crate::files::workspace_root;
use crate::ranking::Sort;

#[derive(Serialize)]
struct DynamicWatchlist {
    name: String,
    cover: String,
    updated_at: String,
    videos: Vec<WatchlistVideo>,
}

impl DynamicWatchlist {
    fn new(name: &str, cover: &str, mut videos: Vec<WatchlistVideo>, now: Timestamp) -> Self {
        videos.sort_by_key(|video| video.sort);
        Self {
            name: name.to_owned(),
            cover: cover.to_owned(),
            updated_at: now
                .to_zoned_datetime(jiff::tz::get!("Asia/Shanghai"))
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string(),
            videos,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(crate) struct WatchlistVideo {
    pub(crate) tmdb_id: u64,
    pub(crate) tmdb_type: MediaType,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) sort: Sort,
}

#[derive(Debug, Serialize, Deserialize, Clone, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MediaType {
    Tv,
    Movie,
}

pub(crate) fn write_dynamic_watchlist(
    filename: &str,
    name: &str,
    cover: &str,
    videos: Vec<WatchlistVideo>,
) -> anyhow::Result<()> {
    let data = DynamicWatchlist::new(name, cover, videos, Timestamp::now());
    let path = workspace_root().join("data").join(filename);
    std::fs::write(path, serde_json::to_vec(&data)?)?;
    Ok(())
}

#[test]
fn sorts_stably_with_defaults_and_bounds() {
    let videos = serde_json::from_str(
        r#"[
        {"tmdb_id":4,"tmdb_type":"tv","title":"High","sort":5001},
        {"tmdb_id":3,"tmdb_type":"movie","title":"Missing"},
        {"tmdb_id":2,"tmdb_type":"tv","title":"Explicit","sort":80},
        {"tmdb_id":1,"tmdb_type":"movie","title":"Low","sort":0}
    ]"#,
    )
    .unwrap();
    let list = DynamicWatchlist::new("Test", "", videos, Timestamp::UNIX_EPOCH);
    let order: Vec<_> = list
        .videos
        .iter()
        .map(|v| (v.tmdb_id, serde_json::to_value(v.sort).unwrap()))
        .collect();
    assert_eq!(
        order,
        [
            (1, 1.into()),
            (3, 80.into()),
            (2, 80.into()),
            (4, 5000.into())
        ]
    );
}

#[test]
fn dynamic_watchlist_preserves_json_format_and_shanghai_timezone() {
    let json = r#"
{
    "name": "热门电影",
    "cover": "https://emos.local/image.png",
    "updated_at": "2026-01-28 00:22:33",
    "videos": [
        {
            "tmdb_id": 1024,
            "tmdb_type": "tv",
            "title": "电视标题",
            "sort": 80
        },
        {
            "tmdb_id": 2048,
            "tmdb_type": "movie",
            "title": "电影标题",
            "sort": 80
        }
    ]
}
    "#;

    let watchlist = DynamicWatchlist::new(
        "热门电影",
        "https://emos.local/image.png",
        vec![
            WatchlistVideo {
                tmdb_id: 1024,
                tmdb_type: MediaType::Tv,
                title: "电视标题".to_string(),
                sort: Sort::default(),
            },
            WatchlistVideo {
                tmdb_id: 2048,
                tmdb_type: MediaType::Movie,
                title: "电影标题".to_string(),
                sort: Sort::default(),
            },
        ],
        "2026-01-27T16:22:33Z".parse().unwrap(),
    );
    assert_eq!(
        serde_json::to_value(&watchlist).unwrap(),
        serde_json::from_str::<serde_json::Value>(json).unwrap()
    );
}
