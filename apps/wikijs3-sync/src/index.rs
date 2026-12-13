//! The Meilisearch side, through the shared core.

use crate::document::Wiki3Document;
use crate::search::{Candidate, CandidateQuery, CandidateSource};
use crate::sync::{BoxError, DocumentSink};
use serde::Deserialize;
use std::sync::Arc;
use wikijs_meili_core::{Query, SearchIndex};

/// Attributes the search routes filter on, set at startup.
pub const FILTERABLE: &[&str] = &["id", "path", "hash", "siteId", "locale", "tags"];

pub struct MeiliSink(pub Arc<SearchIndex>);

impl DocumentSink for MeiliSink {
    async fn upsert(&self, doc: &Wiki3Document) -> Result<(), BoxError> {
        Ok(self.0.upsert_document(doc).await?)
    }

    async fn delete(&self, id: &str) -> Result<(), BoxError> {
        Ok(self.0.delete_document(id).await?)
    }

    async fn ids(&self) -> Result<Vec<String>, BoxError> {
        Ok(self.0.document_ids().await?)
    }
}

pub struct MeiliCandidates(pub Arc<SearchIndex>);

#[derive(Deserialize)]
struct IdOnly {
    id: String,
}

impl CandidateSource for MeiliCandidates {
    async fn candidates(&self, q: &CandidateQuery) -> Result<Vec<Candidate>, BoxError> {
        let hits = self
            .0
            .query::<IdOnly>(&Query {
                text: &q.text,
                attributes: q.attributes,
                filter: Some(&q.filter),
                limit: q.limit,
                offset: q.offset,
            })
            .await?;
        Ok(hits
            .into_iter()
            .map(|hit| Candidate {
                id: hit.document.id,
                score: hit.score,
            })
            .collect())
    }
}
