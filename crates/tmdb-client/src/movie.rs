use serde::Deserialize;
use serde::Serialize;

use crate::Client;
use crate::client::Page;

#[derive(Debug, Serialize, Deserialize)]
pub struct Movie {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub original_title: String,
    #[serde(default)]
    pub overview: String,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub release_date: Option<String>,
    #[serde(default)]
    pub vote_average: f64,
    #[serde(default)]
    pub vote_count: u64,
    #[serde(default)]
    pub popularity: f64,
    #[serde(default)]
    pub genre_ids: Vec<u64>,
    pub adult: Option<bool>,
    pub original_language: Option<String>,
    pub video: Option<bool>,
}

impl Client {
    pub async fn search_movie(
        &self,
        query: &str,
        year: Option<impl AsRef<str>>,
        page: Option<u64>,
    ) -> anyhow::Result<Page<Movie>> {
        self.search("movie", query, year.as_ref().map(AsRef::as_ref), page)
            .await
    }

    pub async fn movie_popular(&self, page: Option<u64>) -> anyhow::Result<Page<Movie>> {
        self.popular("movie", page).await
    }

    pub(crate) async fn high_rated_scifi_movie(
        &self,
        page: Option<u64>,
    ) -> anyhow::Result<Page<Movie>> {
        self.high_rated("movie", "878", page).await
    }

    /// Get movie details by TMDB ID
    /// https://developer.themoviedb.org/reference/movie-details
    pub async fn get_movie(&self, movie_id: &str) -> anyhow::Result<Movie> {
        self.details(&format!("movie/{movie_id}")).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn test_movie_popular() -> anyhow::Result<()> {
        let api = Client::from_env()?;
        let result = api.movie_popular(Some(1)).await?;
        println!("Found {} popular movies", result.results.len());
        assert!(!result.results.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn test_high_rated_scifi_movie() -> anyhow::Result<()> {
        let api = Client::from_env()?;
        let result = api.high_rated_scifi_movie(Some(1)).await?;
        println!("Found {} high-rated sci-fi movies", result.total_results);
        assert!(!result.results.is_empty());
        Ok(())
    }

    #[tokio::test]
    #[ignore]
    async fn test_get_movie() -> anyhow::Result<()> {
        let api = Client::from_env()?;
        let movie = api.get_movie("550").await?; // Fight Club
        println!("Movie: {} (id: {})", movie.title, movie.id);
        assert_eq!(movie.id, 550);
        Ok(())
    }
}
