use serde::Deserialize;
use serde::Serialize;

use crate::Client;
pub use crate::client::Page;
use crate::movie::Movie;
use crate::tv::TvSeries;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "media_type", rename_all = "lowercase")]
pub enum MediaItem {
    Movie(Movie),
    Tv(TvSeries),
    Person(Person),
    Collection,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Person {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub original_name: String,
    pub profile_path: Option<String>,
    #[serde(default)]
    pub known_for: Vec<MediaItem>,
    pub gender: Option<u8>,
    pub known_for_department: Option<String>,
    #[serde(default)]
    pub popularity: f64,
    pub adult: Option<bool>,
}

impl Client {
    /// Collect both rankings separately so each retains its own source order.
    pub async fn high_rated_scifi(&self) -> anyhow::Result<(Vec<TvSeries>, Vec<Movie>)> {
        let tv = Page::collect_all(async |page| self.high_rated_scifi_tv(Some(page)).await).await?;
        let movies =
            Page::collect_all(async |page| self.high_rated_scifi_movie(Some(page)).await).await?;
        Ok((tv, movies))
    }

    pub async fn search_multi(
        &self,
        query: &str,
        page: Option<u64>,
    ) -> anyhow::Result<Page<MediaItem>> {
        self.search("multi", query, None, page).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn test_search_multi() -> anyhow::Result<()> {
        let api = Client::from_env()?;
        let result = api.search_multi("辛德勒的名单", None).await?;
        println!("Found {} results", result.total_results);
        for item in result.results {
            match item {
                MediaItem::Movie(m) => println!("Movie: {}, id: {}", m.title, m.id),
                MediaItem::Tv(t) => println!("TV: {}", t.name),
                MediaItem::Person(p) => println!("Person: {}", p.name),
                _ => {}
            }
        }
        Ok(())
    }
}
