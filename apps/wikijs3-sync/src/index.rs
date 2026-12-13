//! The Meilisearch side, through the shared core.

use crate::document::Wiki3Document;
use crate::sync::{BoxError, DocumentSink};
use wikijs_meili_core::SearchIndex;

pub struct MeiliSink(pub SearchIndex);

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
