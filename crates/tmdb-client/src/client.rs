use std::env;

use anyhow::Context;
use emos_http::RequestBuilderExt;
use reqwest::Client as HttpClient;
use reqwest::RequestBuilder;
use reqwest::header;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;

const BASE_URL: &str = "https://api.themoviedb.org/3";

#[derive(Debug, Serialize, Deserialize)]
pub struct Page<T> {
    pub page: u64,
    pub results: Vec<T>,
    pub total_pages: u64,
    pub total_results: u64,
}

impl<T> Page<T> {
    /// Fetch pages in source order, including the final non-empty page.
    pub(crate) async fn collect_all(
        fetch: impl AsyncFn(u64) -> anyhow::Result<Self>,
    ) -> anyhow::Result<Vec<T>> {
        let mut items = Vec::new();
        for page in 1.. {
            let response = fetch(page).await?;
            if response.results.is_empty() {
                break;
            }
            items.extend(response.results);
            if page >= response.total_pages {
                break;
            }
        }
        Ok(items)
    }
}

pub struct Client {
    client: HttpClient,
}

fn authorization_headers(token: &str) -> anyhow::Result<header::HeaderMap> {
    let mut headers = header::HeaderMap::new();
    let mut value = header::HeaderValue::from_str(&format!("Bearer {token}"))
        .context("Invalid TMDB_ACCESS_TOKEN format")?;
    value.set_sensitive(true);
    headers.insert(header::AUTHORIZATION, value);
    Ok(headers)
}

impl Client {
    pub fn from_env() -> anyhow::Result<Self> {
        let token = env::var("TMDB_ACCESS_TOKEN")?;
        let client = HttpClient::builder()
            .default_headers(authorization_headers(&token)?)
            .build()
            .context("Failed to build reqwest client")?;

        Ok(Self { client })
    }

    fn request(&self, path: &str) -> RequestBuilder {
        self.client.get(format!("{BASE_URL}/{path}"))
    }

    pub(crate) async fn details<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        self.request(path)
            .send_json()
            .await
            .with_context(|| format!("Failed to fetch {path}"))
    }

    fn page_request(&self, path: &str, page: Option<u64>) -> RequestBuilder {
        let request = self.request(path);
        match page {
            Some(page) => request.query(&[("page", page)]),
            None => request,
        }
    }

    fn search_request(
        &self,
        kind: &str,
        query: &str,
        year: Option<&str>,
        page: Option<u64>,
    ) -> RequestBuilder {
        let mut request = self
            .page_request(&format!("search/{kind}"), page)
            .query(&[("query", query)]);
        if let Some(year) = year {
            request = request.query(&[("year", year)]);
        }
        request
    }

    pub(crate) async fn search<T: DeserializeOwned>(
        &self,
        kind: &str,
        query: &str,
        year: Option<&str>,
        page: Option<u64>,
    ) -> anyhow::Result<Page<T>> {
        self.search_request(kind, query, year, page)
            .send_json()
            .await
            .with_context(|| format!("Failed to search {kind}"))
    }

    pub(crate) async fn popular<T: DeserializeOwned>(
        &self,
        kind: &str,
        page: Option<u64>,
    ) -> anyhow::Result<Page<T>> {
        self.page_request(&format!("{kind}/popular"), page)
            .send_json()
            .await
            .with_context(|| format!("Failed to fetch popular {kind}"))
    }

    fn discovery_request(&self, kind: &str, genre: &str, page: Option<u64>) -> RequestBuilder {
        self.page_request(&format!("discover/{kind}"), Some(page.unwrap_or(1)))
            .query(&[
                ("sort_by", "vote_average.desc"),
                ("vote_count.gte", "500"),
                ("vote_average.gte", "7.5"),
                ("with_genres", genre),
            ])
    }

    pub(crate) async fn high_rated<T: DeserializeOwned>(
        &self,
        kind: &str,
        genre: &str,
        page: Option<u64>,
    ) -> anyhow::Result<Page<T>> {
        self.discovery_request(kind, genre, page)
            .send_json()
            .await
            .with_context(|| format!("Failed to discover {kind}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_preserves_rating_order_and_genre_across_pages() {
        let api = Client {
            client: HttpClient::new(),
        };
        for page in [None, Some(2)] {
            let request = api.discovery_request("tv", "10765", page).build().unwrap();
            assert_eq!(request.url().path(), "/3/discover/tv");
            let params = request
                .url()
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            assert_eq!(params["page"], page.unwrap_or(1).to_string());
            assert_eq!(params["sort_by"], "vote_average.desc");
            assert_eq!(params["with_genres"], "10765");
            assert_eq!(params["vote_count.gte"], "500");
            assert_eq!(params["vote_average.gte"], "7.5");
        }
    }

    #[test]
    fn search_encodes_the_query_and_omits_unused_filters() {
        let api = Client {
            client: HttpClient::new(),
        };
        let search = api
            .search_request("movie", "A & B", Some("2026"), Some(2))
            .build()
            .unwrap();
        assert_eq!(search.url().path(), "/3/search/movie");
        assert_eq!(search.url().query(), Some("page=2&query=A+%26+B&year=2026"));
        let multi = api
            .search_request("multi", "Show", None, None)
            .build()
            .unwrap();
        assert_eq!(multi.url().query(), Some("query=Show"));
    }

    #[tokio::test]
    async fn collects_single_and_multi_page_rankings_including_the_last_page() {
        for total_pages in [1, 3] {
            let items = Page::collect_all(async |page| {
                assert!(page <= total_pages);
                Ok(Page {
                    page,
                    results: vec![page],
                    total_pages,
                    total_results: total_pages,
                })
            })
            .await
            .unwrap();
            assert_eq!(items, (1..=total_pages).collect::<Vec<_>>());
        }
    }

    #[tokio::test]
    async fn stops_on_an_empty_page_when_the_total_is_stale() {
        let items = Page::collect_all(async |page| {
            assert!(page <= 2);
            Ok(Page {
                page,
                results: if page == 1 { vec![42] } else { vec![] },
                total_pages: 3,
                total_results: 3,
            })
        })
        .await
        .unwrap();
        assert_eq!(items, [42]);
    }
}
