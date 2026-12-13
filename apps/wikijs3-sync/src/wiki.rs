//! Wiki.js 3 REST client, authenticated with an API key. The wiki's API has
//! to be turned on (Administration → API), and the key needs read access to
//! every page that should be searchable.

use crate::document::Page;
use crate::sync::{BoxError, PageSource};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

pub struct WikiClient {
    http: Client,
    api: String,
    api_key: SecretString,
    site_id: String,
}

/// `pages/search` answers at most this many results per request.
const SEARCH_PAGE: usize = 100;

#[derive(Deserialize)]
struct Bootstrap {
    site: Site,
}

#[derive(Deserialize)]
struct Site {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchResults {
    results: Vec<SearchHit>,
    total_hits: usize,
}

#[derive(Deserialize)]
struct SearchHit {
    id: String,
}

impl WikiClient {
    /// `site_id` defaults to the site Wiki.js serves for `wiki_url`.
    pub async fn connect(
        wiki_url: &str,
        api_key: SecretString,
        site_id: Option<String>,
    ) -> Result<Self, BoxError> {
        let http = Client::builder()
            .user_agent(concat!("wikijs3-sync/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let api = format!("{}/_api", wiki_url.trim_end_matches('/'));
        let site_id = match site_id {
            Some(id) => id,
            None => {
                http.get(format!("{api}/bootstrap"))
                    .send()
                    .await?
                    .error_for_status()?
                    .json::<Bootstrap>()
                    .await?
                    .site
                    .id
            }
        };
        Ok(Self {
            http,
            api,
            api_key,
            site_id,
        })
    }

    pub fn site_id(&self) -> &str {
        &self.site_id
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}/sites/{}/{path}", self.api, self.site_id))
            .bearer_auth(self.api_key.expose_secret())
    }
}

impl PageSource for WikiClient {
    async fn page(&self, id: &str) -> Result<Option<Page>, BoxError> {
        let res = self
            .get(&format!("pages/{id}"))
            .query(&[("withContent", "true")])
            .send()
            .await?;
        if res.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(res.error_for_status()?.json().await?))
    }

    /// Wiki.js 3 has no working "list pages" endpoint yet (it answers an
    /// empty list), so page through a search with no query, which matches
    /// every page the key may read and that is not marked unsearchable.
    async fn page_ids(&self) -> Result<Vec<String>, BoxError> {
        let mut ids = Vec::new();
        loop {
            let page: SearchResults = self
                .get("pages/search")
                .query(&[
                    ("limit", SEARCH_PAGE.to_string()),
                    ("offset", ids.len().to_string()),
                    ("orderBy", "id".to_owned()),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let fetched = page.results.len();
            ids.extend(page.results.into_iter().map(|hit| hit.id));
            if fetched < SEARCH_PAGE || ids.len() >= page.total_hits {
                return Ok(ids);
            }
        }
    }
}
