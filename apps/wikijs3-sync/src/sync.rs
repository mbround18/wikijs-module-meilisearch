//! Keeps the index in step with Wiki.js: one page per webhook event, and a
//! full reconcile on startup and on a timer (Wiki.js drops a delivery after
//! its retries run out, so events alone can drift).

use crate::document::{Page, Wiki3Document};
use serde::Deserialize;
use std::collections::HashSet;
use std::future::Future;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Where pages come from: the Wiki.js 3 REST API in production.
pub trait PageSource: Send + Sync {
    /// The page with its source, or `None` if it does not exist (any more).
    fn page(&self, id: &str) -> impl Future<Output = Result<Option<Page>, BoxError>> + Send;
    /// Ids of every page that could be indexed.
    fn page_ids(&self) -> impl Future<Output = Result<Vec<String>, BoxError>> + Send;
}

/// Where documents go: the Meilisearch index in production.
pub trait DocumentSink: Send + Sync {
    fn upsert(&self, doc: &Wiki3Document) -> impl Future<Output = Result<(), BoxError>> + Send;
    fn delete(&self, id: &str) -> impl Future<Output = Result<(), BoxError>> + Send;
    fn ids(&self) -> impl Future<Output = Result<Vec<String>, BoxError>> + Send;
}

/// The body Wiki.js 3 POSTs to a webhook.
#[derive(Debug, Deserialize)]
pub struct WebhookEvent {
    pub event: String,
    #[serde(default)]
    pub data: EventData,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventData {
    pub id: Option<String>,
    pub site_id: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Indexed,
    Removed,
    Ignored,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RebuildReport {
    pub indexed: usize,
    pub removed: usize,
}

pub struct Syncer<S, D> {
    source: S,
    sink: D,
    site_id: String,
}

impl<S: PageSource, D: DocumentSink> Syncer<S, D> {
    pub fn new(source: S, sink: D, site_id: String) -> Self {
        Self {
            source,
            sink,
            site_id,
        }
    }

    /// Index, re-index or remove one page.
    async fn sync_page(&self, id: &str) -> Result<Outcome, BoxError> {
        let doc = self
            .source
            .page(id)
            .await?
            .and_then(|page| Wiki3Document::from_page(&self.site_id, page));
        match doc {
            Some(doc) => {
                self.sink.upsert(&doc).await?;
                Ok(Outcome::Indexed)
            }
            None => {
                self.sink.delete(id).await?;
                Ok(Outcome::Removed)
            }
        }
    }

    pub async fn apply(&self, event: &WebhookEvent) -> Result<Outcome, BoxError> {
        if event
            .data
            .site_id
            .as_deref()
            .is_some_and(|site| site != self.site_id)
        {
            return Ok(Outcome::Ignored);
        }
        let Some(id) = event.data.id.as_deref() else {
            return Ok(Outcome::Ignored);
        };
        match event.event.as_str() {
            // A rename keeps the id; re-reading the page picks up its new path.
            "page:create" | "page:edit" | "page:rename" => self.sync_page(id).await,
            "page:delete" => {
                self.sink.delete(id).await?;
                Ok(Outcome::Removed)
            }
            _ => Ok(Outcome::Ignored),
        }
    }

    /// Re-index every page and drop documents whose page is gone or no
    /// longer indexable.
    pub async fn rebuild(&self) -> Result<RebuildReport, BoxError> {
        // Snapshot the index first: a page a webhook indexes while this runs
        // is not in the snapshot, so it cannot be mistaken for a stale one.
        let before = self.sink.ids().await?;
        let mut report = RebuildReport::default();
        let mut kept = HashSet::new();
        let mut seen = HashSet::new();
        for id in self.source.page_ids().await? {
            if self.sync_page(&id).await? == Outcome::Indexed {
                report.indexed += 1;
                kept.insert(id.clone());
            }
            seen.insert(id);
        }
        for id in before.iter().filter(|id| !kept.contains(*id)) {
            // A page the loop saw was already removed by `sync_page`.
            if !seen.contains(id) {
                self.sink.delete(id).await?;
            }
            report.removed += 1;
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::page;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeWiki(BTreeMap<String, Page>);

    impl PageSource for FakeWiki {
        async fn page(&self, id: &str) -> Result<Option<Page>, BoxError> {
            Ok(self.0.get(id).cloned())
        }
        async fn page_ids(&self) -> Result<Vec<String>, BoxError> {
            Ok(self.0.keys().cloned().collect())
        }
    }

    #[derive(Default)]
    struct FakeIndex(Mutex<BTreeMap<String, Wiki3Document>>);

    impl DocumentSink for FakeIndex {
        async fn upsert(&self, doc: &Wiki3Document) -> Result<(), BoxError> {
            self.0.lock().unwrap().insert(doc.id.clone(), doc.clone());
            Ok(())
        }
        async fn delete(&self, id: &str) -> Result<(), BoxError> {
            self.0.lock().unwrap().remove(id);
            Ok(())
        }
        async fn ids(&self) -> Result<Vec<String>, BoxError> {
            Ok(self.0.lock().unwrap().keys().cloned().collect())
        }
    }

    fn syncer(pages: &[Page]) -> Syncer<FakeWiki, FakeIndex> {
        let wiki = FakeWiki(pages.iter().map(|p| (p.id.clone(), p.clone())).collect());
        Syncer::new(wiki, FakeIndex::default(), "site".to_owned())
    }

    fn event(name: &str, id: &str) -> WebhookEvent {
        WebhookEvent {
            event: name.to_owned(),
            data: EventData {
                id: Some(id.to_owned()),
                site_id: Some("site".to_owned()),
            },
        }
    }

    fn indexed(s: &Syncer<FakeWiki, FakeIndex>) -> Vec<String> {
        s.sink.0.lock().unwrap().keys().cloned().collect()
    }

    #[tokio::test]
    async fn create_edit_and_rename_index_the_current_page() {
        let s = syncer(&[page("p1")]);
        for name in ["page:create", "page:edit", "page:rename"] {
            assert_eq!(s.apply(&event(name, "p1")).await.unwrap(), Outcome::Indexed);
        }
        assert_eq!(indexed(&s), vec!["p1"]);
    }

    #[tokio::test]
    async fn edit_to_an_unindexable_page_removes_it() {
        let mut draft = page("p1");
        draft.publish_state = "draft".to_owned();
        let s = syncer(&[draft]);
        s.sink
            .upsert(&Wiki3Document::from_page("site", page("p1")).unwrap())
            .await
            .unwrap();
        assert_eq!(
            s.apply(&event("page:edit", "p1")).await.unwrap(),
            Outcome::Removed
        );
        assert!(indexed(&s).is_empty());
    }

    #[tokio::test]
    async fn delete_removes_without_reading_the_page() {
        let s = syncer(&[]);
        s.sink
            .upsert(&Wiki3Document::from_page("site", page("p1")).unwrap())
            .await
            .unwrap();
        assert_eq!(
            s.apply(&event("page:delete", "p1")).await.unwrap(),
            Outcome::Removed
        );
        assert!(indexed(&s).is_empty());
    }

    #[tokio::test]
    async fn other_events_and_other_sites_are_ignored() {
        let s = syncer(&[page("p1")]);
        assert_eq!(
            s.apply(&event("user:login", "p1")).await.unwrap(),
            Outcome::Ignored
        );
        let mut other_site = event("page:create", "p1");
        other_site.data.site_id = Some("elsewhere".to_owned());
        assert_eq!(s.apply(&other_site).await.unwrap(), Outcome::Ignored);
        assert!(indexed(&s).is_empty());
    }

    #[tokio::test]
    async fn rebuild_indexes_pages_and_drops_stale_documents() {
        let mut draft = page("p2");
        draft.publish_state = "draft".to_owned();
        let s = syncer(&[page("p1"), draft]);
        for stale in ["p2", "gone"] {
            let mut doc = Wiki3Document::from_page("site", page("p1")).unwrap();
            doc.id = stale.to_owned();
            s.sink.upsert(&doc).await.unwrap();
        }
        let report = s.rebuild().await.unwrap();
        // p2 became a draft and "gone" has no page any more.
        assert_eq!(
            report,
            RebuildReport {
                indexed: 1,
                removed: 2
            }
        );
        assert_eq!(indexed(&s), vec!["p1"]);
    }
}
