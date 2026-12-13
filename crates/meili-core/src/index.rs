use crate::page::WikiPage;
use crate::query::SerializableSearchResult;
use meilisearch_sdk::client::Client;
use meilisearch_sdk::documents::{DocumentDeletionQuery, DocumentsQuery};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{context}: {source}")]
    Meilisearch {
        context: &'static str,
        #[source]
        source: meilisearch_sdk::errors::Error,
    },
    #[error("Index {0} not ready after retries")]
    IndexNotReady(String),
}

fn meili(context: &'static str) -> impl FnOnce(meilisearch_sdk::errors::Error) -> Error {
    move |source| Error::Meilisearch { context, source }
}

/// A search for [`SearchIndex::query`].
pub struct Query<'a> {
    pub text: &'a str,
    /// Attributes the words are matched against.
    pub attributes: &'a [&'a str],
    /// A Meilisearch filter expression over filterable attributes.
    pub filter: Option<&'a str>,
    pub limit: usize,
    pub offset: usize,
}

/// A matching document and its ranking score (0 to 1, higher is better).
pub struct Hit<T> {
    pub document: T,
    pub score: f64,
}

const READY_RETRIES: u32 = 10;
const READY_DELAY: Duration = Duration::from_millis(300);

/// One Meilisearch index holding every indexed Wiki.js page, keyed by page id.
pub struct SearchIndex {
    client: Client,
    index_name: String,
}

impl SearchIndex {
    pub fn new(host: String, api_key: String, index_name: String) -> Result<Self, Error> {
        let client = Client::new(host, Some(api_key)).map_err(meili("Failed to create client"))?;
        Ok(Self { client, index_name })
    }

    pub fn index_name(&self) -> &str {
        &self.index_name
    }

    pub async fn health(&self) -> Result<(), Error> {
        self.client
            .health()
            .await
            .map(|_| ())
            .map_err(meili("Error health checking"))
    }

    /// Create the index if it is missing, wait until Meilisearch reports it
    /// ready, and set the filterable attributes. `sleep` waits between
    /// readiness checks; it differs between wasm32 and native runtimes.
    pub async fn ensure_ready<S, F>(&self, sleep: S) -> Result<(), Error>
    where
        S: Fn(Duration) -> F,
        F: Future<Output = ()>,
    {
        let index_name = &self.index_name;

        let index_exists = match self.client.get_index(index_name).await {
            Ok(_) => true,
            Err(e) if e.to_string().contains("index_not_found") => false,
            Err(e) => return Err(meili("Error checking index existence")(e)),
        };

        if !index_exists {
            self.client
                .create_index(index_name, Some("id"))
                .await
                .map_err(meili("Error creating index"))?;
        }

        let mut retries = 0;
        loop {
            let mut index = self.client.index(index_name);
            match index.get_primary_key().await {
                Ok(Some(_)) => {
                    log::info!("Index {} is ready after {} retries", index_name, retries);
                    break;
                }
                Ok(None) | Err(_) => {
                    if retries >= READY_RETRIES {
                        log::warn!("Index {} not ready after {} retries", index_name, retries);
                        return Err(Error::IndexNotReady(index_name.clone()));
                    }
                    retries += 1;
                    sleep(READY_DELAY).await;
                }
            }
        }

        self.client
            .index(index_name)
            .set_filterable_attributes(["path", "hash", "id"])
            .await
            .map_err(meili("Error setting filterable attributes"))?;
        Ok(())
    }

    /// Replace the filterable attributes and wait until Meilisearch has
    /// applied them, so a filter on them works as soon as this returns.
    pub async fn set_filterable(&self, attributes: &[&str]) -> Result<(), Error> {
        let task = self
            .client
            .index(&self.index_name)
            .set_filterable_attributes(attributes)
            .await
            .map_err(meili("Error setting filterable attributes"))?;
        task.wait_for_completion(&self.client, None, Some(Duration::from_secs(30)))
            .await
            .map(|_| ())
            .map_err(meili("Error waiting for filterable attributes"))
    }

    /// One page of hits for `query`, best first, each with its ranking score.
    pub async fn query<T>(&self, query: &Query<'_>) -> Result<Vec<Hit<T>>, Error>
    where
        T: DeserializeOwned + Send + Sync + 'static,
    {
        let index = self.client.index(&self.index_name);
        let mut search = index.search();
        search
            .with_query(query.text)
            .with_attributes_to_search_on(query.attributes)
            .with_limit(query.limit)
            .with_offset(query.offset)
            .with_show_ranking_score(true);
        if let Some(filter) = query.filter {
            search.with_filter(filter);
        }
        let results = search
            .execute::<T>()
            .await
            .map_err(meili("Error executing query"))?;
        Ok(results
            .hits
            .into_iter()
            .map(|hit| Hit {
                score: hit.ranking_score.unwrap_or_default(),
                document: hit.result,
            })
            .collect())
    }

    pub async fn search(&self, q: &str) -> Result<SerializableSearchResult, Error> {
        log::info!("Executing query: {}", q);
        self.client
            .index(&self.index_name)
            .search()
            .with_attributes_to_search_on(&[
                "title",
                "description",
                "content",
                "tags",
                "author_name",
            ])
            .with_query(q)
            .execute()
            .await
            .map(SerializableSearchResult::from)
            .map_err(meili("Error executing query"))
    }

    /// Add the page, or replace the document with the same id.
    pub async fn upsert(&self, page: &WikiPage) -> Result<(), Error> {
        log::info!("Adding document: {:?}", serde_json::to_string_pretty(page));
        self.upsert_document(page).await
    }

    /// Add any document keyed by `id`, or replace the one with the same id.
    pub async fn upsert_document<T>(&self, document: &T) -> Result<(), Error>
    where
        T: Serialize + Send + Sync,
    {
        self.client
            .index(&self.index_name)
            .add_documents(std::slice::from_ref(document), Some("id"))
            .await
            .map(|_| ())
            .map_err(meili("Error adding document"))
    }

    /// Remove the document with this id; a missing document is not an error.
    pub async fn delete_document(&self, id: &str) -> Result<(), Error> {
        log::info!("Deleting document: {}", id);
        self.client
            .index(&self.index_name)
            .delete_document(id)
            .await
            .map(|_| ())
            .map_err(meili("Error deleting document"))
    }

    /// Every document id in the index, for reconciling against the source.
    pub async fn document_ids(&self) -> Result<Vec<String>, Error> {
        #[derive(Deserialize)]
        struct IdOnly {
            id: serde_json::Value,
        }
        const PAGE: usize = 1000;
        let index = self.client.index(&self.index_name);
        let mut ids = Vec::new();
        let mut offset = 0;
        loop {
            let mut query = DocumentsQuery::new(&index);
            query
                .with_fields(["id"])
                .with_limit(PAGE)
                .with_offset(offset);
            let page = query
                .execute::<IdOnly>()
                .await
                .map_err(meili("Error listing documents"))?;
            let fetched = page.results.len();
            ids.extend(page.results.into_iter().map(|doc| match doc.id {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            }));
            if fetched < PAGE {
                return Ok(ids);
            }
            offset += fetched;
        }
    }

    pub async fn delete(&self, id: u64) -> Result<(), Error> {
        log::warn!("Deleting page: {}", id);
        let index = self.client.index(&self.index_name);
        let filter = format!("id = {}", id);
        let mut binding = DocumentDeletionQuery::new(&index);
        let query = binding.with_filter(&filter);
        index
            .delete_documents_with(query)
            .await
            .map(|_| ())
            .map_err(meili("Error deleting document"))
    }
}
