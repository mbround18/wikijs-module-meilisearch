//! Answers Wiki.js 3's two search-box routes from Meilisearch:
//! `GET /_api/sites/:siteId/pages/search` and `.../pages/suggest`, in the
//! same response shape Wiki.js uses.
//!
//! Meilisearch only ranks. Whether a caller may see a hit is decided by
//! Wiki.js: each candidate page is fetched from Wiki.js with the caller's own
//! session cookie or API key, and dropped unless Wiki.js serves it to them.
//! The fields returned come from that same answer, so they are never stale.
//! Anything this cannot answer the way Wiki.js would (filters Meilisearch
//! does not have, an empty query) is left to Wiki.js.

use crate::sync::BoxError;
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::future::Future;

/// The caller's credentials, forwarded verbatim to Wiki.js.
#[derive(Debug, Clone, Default)]
pub struct Credentials {
    pub cookie: Option<String>,
    pub authorization: Option<String>,
}

/// A page as Wiki.js serves it to one caller (no content).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisiblePage {
    pub id: String,
    pub path: String,
    pub locale: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_color: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default = "yes")]
    pub is_searchable: bool,
}

fn yes() -> bool {
    true
}

/// Asks Wiki.js what a caller may see.
pub trait PageAccess: Send + Sync {
    /// The page as Wiki.js serves it to `creds`, or `None` if it does not
    /// (missing, not readable, or not live for them).
    fn page_as(
        &self,
        creds: &Credentials,
        id: &str,
    ) -> impl Future<Output = Result<Option<VisiblePage>, BoxError>> + Send;
}

/// What to ask Meilisearch for.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateQuery {
    pub text: String,
    pub attributes: &'static [&'static str],
    pub filter: String,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: String,
    pub score: f64,
}

/// Ranked page ids from the index.
pub trait CandidateSource: Send + Sync {
    fn candidates(
        &self,
        query: &CandidateQuery,
    ) -> impl Future<Output = Result<Vec<Candidate>, BoxError>> + Send;
}

/// Query string of `pages/search`, as Wiki.js 3.9 accepts it.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    pub query: Option<String>,
    pub path: Option<String>,
    pub locales: Option<String>,
    pub tags: Option<String>,
    pub tags_match: Option<String>,
    pub editor: Option<String>,
    pub publish_state: Option<String>,
    pub creator_id: Option<String>,
    pub author_id: Option<String>,
    pub order_by: Option<String>,
    pub order_by_direction: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

/// Query string of `pages/suggest`.
#[derive(Debug, Default, Deserialize)]
pub struct SuggestParams {
    pub query: Option<String>,
    pub locale: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub id: String,
    pub path: String,
    pub locale: String,
    pub title: String,
    pub icon: Option<String>,
    pub icon_color: String,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub relevancy: f64,
    /// Wiki.js renders this as HTML; always null here rather than risk
    /// returning markup built from page text.
    pub highlight: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    /// Matches the caller may see among the candidates checked; exact unless
    /// more than [`MAX_CANDIDATES`] pages matched.
    pub total_hits: usize,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SuggestResult {
    pub id: String,
    pub path: String,
    pub locale: String,
    pub title: String,
    pub icon: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SuggestResponse {
    pub results: Vec<SuggestResult>,
}

/// Either an answer, or "let Wiki.js answer this one".
#[derive(Debug, PartialEq)]
pub enum Decision<T> {
    Answer(T),
    Passthrough,
}

/// Candidates fetched from Meilisearch per round.
const BATCH: usize = 50;
/// Most candidates permission-checked for one request.
pub const MAX_CANDIDATES: usize = 300;
/// Wiki.js page checks in flight per request.
const CONCURRENCY: usize = 16;

const SEARCH_ATTRIBUTES: &[&str] = &["title", "description", "content", "tags"];
/// Wiki.js suggestions match titles and paths only, never bodies.
const SUGGEST_ATTRIBUTES: &[&str] = &["title", "path"];

/// A value inside a Meilisearch filter string.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn list(csv: Option<&str>) -> Vec<String> {
    csv.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub struct SearchService<C, A> {
    candidates: C,
    access: A,
    site_id: String,
}

impl<C: CandidateSource, A: PageAccess> SearchService<C, A> {
    pub fn new(candidates: C, access: A, site_id: String) -> Self {
        Self {
            candidates,
            access,
            site_id,
        }
    }

    pub fn site_id(&self) -> &str {
        &self.site_id
    }

    /// The first `wanted` candidates the caller may see, in rank order, and
    /// how many visible ones were found in total among those checked.
    async fn visible(
        &self,
        creds: &Credentials,
        mut query: CandidateQuery,
        wanted: usize,
    ) -> Result<(Vec<(VisiblePage, f64)>, usize), BoxError> {
        let mut found = Vec::new();
        let mut checked = 0;
        loop {
            query.limit = BATCH.min(MAX_CANDIDATES - checked);
            query.offset = checked;
            let batch = self.candidates.candidates(&query).await?;
            let exhausted = batch.len() < query.limit;
            checked += batch.len();
            let pages: Vec<_> = stream::iter(batch)
                .map(|c| async move {
                    let page = self.access.page_as(creds, &c.id).await?;
                    Ok::<_, BoxError>(page.map(|p| (p, c.score)))
                })
                .buffered(CONCURRENCY)
                .collect()
                .await;
            for page in pages {
                if let Some((page, score)) = page?
                    && page.is_searchable
                {
                    found.push((page, score));
                }
            }
            if exhausted || checked >= MAX_CANDIDATES || found.len() >= wanted {
                let total = found.len();
                found.truncate(wanted);
                return Ok((found, total));
            }
        }
    }

    pub async fn search(
        &self,
        creds: &Credentials,
        params: &SearchParams,
    ) -> Result<Decision<SearchResponse>, BoxError> {
        let text = params.query.as_deref().map(str::trim).unwrap_or_default();
        let relevancy = params.order_by.as_deref().is_none_or(|o| o == "relevancy")
            && params
                .order_by_direction
                .as_deref()
                .is_none_or(|d| d == "desc");
        // Requests Wiki.js would reject go to Wiki.js, so the caller gets its
        // own validation error rather than a quietly adjusted answer.
        let valid = text.len() <= 2048
            && params.limit.is_none_or(|l| (1..=100).contains(&l))
            && params
                .tags_match
                .as_deref()
                .is_none_or(|m| m == "all" || m == "any");
        // Filters the index cannot apply the way Wiki.js does go to Wiki.js.
        if text.is_empty()
            || !valid
            || !relevancy
            || params.path.is_some()
            || params.editor.is_some()
            || params.publish_state.is_some()
            || params.creator_id.is_some()
            || params.author_id.is_some()
        {
            return Ok(Decision::Passthrough);
        }
        let limit = params.limit.unwrap_or(25);
        let offset = params.offset.unwrap_or(0);

        let mut filter = vec![format!("siteId = {}", quoted(&self.site_id))];
        let locales = list(params.locales.as_deref());
        if !locales.is_empty() {
            let values: Vec<_> = locales.iter().map(|l| quoted(l)).collect();
            filter.push(format!("locale IN [{}]", values.join(", ")));
        }
        let tags = list(params.tags.as_deref());
        if !tags.is_empty() {
            if params.tags_match.as_deref() == Some("any") {
                let values: Vec<_> = tags.iter().map(|t| quoted(t)).collect();
                filter.push(format!("tags IN [{}]", values.join(", ")));
            } else {
                filter.extend(tags.iter().map(|t| format!("tags = {}", quoted(t))));
            }
        }

        let query = CandidateQuery {
            text: text.to_owned(),
            attributes: SEARCH_ATTRIBUTES,
            filter: filter.join(" AND "),
            limit: 0,
            offset: 0,
        };
        let (found, total) = self.visible(creds, query, offset + limit).await?;
        let results = found
            .into_iter()
            .skip(offset)
            .map(|(p, score)| SearchResult {
                id: p.id,
                path: p.path,
                locale: p.locale,
                title: p.title,
                icon: p.icon,
                icon_color: p.icon_color.unwrap_or_default(),
                tags: p.tags,
                created_at: p.created_at,
                updated_at: p.updated_at,
                relevancy: score,
                highlight: None,
            })
            .collect();
        Ok(Decision::Answer(SearchResponse {
            results,
            total_hits: total,
        }))
    }

    pub async fn suggest(
        &self,
        creds: &Credentials,
        params: &SuggestParams,
    ) -> Result<Decision<SuggestResponse>, BoxError> {
        let text = params.query.as_deref().map(str::trim).unwrap_or_default();
        let Some(locale) = params
            .locale
            .as_deref()
            .filter(|l| (1..=10).contains(&l.len()))
        else {
            return Ok(Decision::Passthrough);
        };
        if text.is_empty()
            || text.len() > 255
            || params.limit.is_some_and(|l| !(1..=20).contains(&l))
        {
            return Ok(Decision::Passthrough);
        }
        let limit = params.limit.unwrap_or(8);
        let query = CandidateQuery {
            text: text.to_owned(),
            attributes: SUGGEST_ATTRIBUTES,
            filter: format!(
                "siteId = {} AND locale = {}",
                quoted(&self.site_id),
                quoted(locale)
            ),
            limit: 0,
            offset: 0,
        };
        let (found, _) = self.visible(creds, query, limit).await?;
        Ok(Decision::Answer(SuggestResponse {
            results: found
                .into_iter()
                .map(|(p, _)| SuggestResult {
                    id: p.id,
                    path: p.path,
                    locale: p.locale,
                    title: p.title,
                    icon: p.icon,
                })
                .collect(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    /// Ranks every id in order; records the queries it was asked.
    struct FakeIndex {
        ids: Vec<String>,
        asked: Mutex<Vec<CandidateQuery>>,
    }

    impl CandidateSource for FakeIndex {
        async fn candidates(&self, q: &CandidateQuery) -> Result<Vec<Candidate>, BoxError> {
            self.asked.lock().unwrap().push(q.clone());
            Ok(self
                .ids
                .iter()
                .skip(q.offset)
                .take(q.limit)
                .enumerate()
                .map(|(i, id)| Candidate {
                    id: id.clone(),
                    score: 1.0 - (q.offset + i) as f64 / 1000.0,
                })
                .collect())
        }
    }

    /// Pages each cookie may read; no cookie means a guest.
    struct FakeWiki {
        readable: HashMap<Option<String>, HashSet<String>>,
        checks: Mutex<usize>,
    }

    impl PageAccess for FakeWiki {
        async fn page_as(
            &self,
            c: &Credentials,
            id: &str,
        ) -> Result<Option<VisiblePage>, BoxError> {
            *self.checks.lock().unwrap() += 1;
            let ok = self
                .readable
                .get(&c.cookie)
                .is_some_and(|ids| ids.contains(id));
            Ok(ok.then(|| VisiblePage {
                id: id.to_owned(),
                path: format!("docs/{id}"),
                locale: "en".to_owned(),
                title: format!("Title {id}"),
                description: None,
                icon: None,
                icon_color: None,
                tags: vec![],
                created_at: "2026-01-01T00:00:00Z".to_owned(),
                updated_at: "2026-01-01T00:00:00Z".to_owned(),
                is_searchable: true,
            }))
        }
    }

    fn service(n: usize, guest_reads: &[usize]) -> SearchService<FakeIndex, FakeWiki> {
        let ids: Vec<String> = (0..n).map(|i| format!("p{i}")).collect();
        let mut readable = HashMap::new();
        readable.insert(None, guest_reads.iter().map(|i| format!("p{i}")).collect());
        readable.insert(Some("admin".to_owned()), ids.iter().cloned().collect());
        SearchService::new(
            FakeIndex {
                ids,
                asked: Mutex::new(vec![]),
            },
            FakeWiki {
                readable,
                checks: Mutex::new(0),
            },
            "site-1".to_owned(),
        )
    }

    fn search(q: &str) -> SearchParams {
        SearchParams {
            query: Some(q.to_owned()),
            ..Default::default()
        }
    }

    fn ids(r: &Decision<SearchResponse>) -> Vec<&str> {
        match r {
            Decision::Answer(r) => r.results.iter().map(|x| x.id.as_str()).collect(),
            Decision::Passthrough => panic!("expected an answer"),
        }
    }

    #[tokio::test]
    async fn guests_only_see_pages_wiki_serves_them() {
        let s = service(5, &[1, 3]);
        let guest = s
            .search(&Credentials::default(), &search("x"))
            .await
            .unwrap();
        assert_eq!(ids(&guest), vec!["p1", "p3"]);
        let admin = Credentials {
            cookie: Some("admin".to_owned()),
            ..Default::default()
        };
        let all = s.search(&admin, &search("x")).await.unwrap();
        assert_eq!(ids(&all), vec!["p0", "p1", "p2", "p3", "p4"]);
    }

    #[tokio::test]
    async fn paging_applies_to_visible_results_and_counts_them() {
        let s = service(200, &(0..200).step_by(2).collect::<Vec<_>>());
        let mut params = search("x");
        params.limit = Some(3);
        params.offset = Some(2);
        let r = s.search(&Credentials::default(), &params).await.unwrap();
        assert_eq!(ids(&r), vec!["p4", "p6", "p8"]);
        // Stops after the first batch: enough visible hits were found.
        assert_eq!(*s.access.checks.lock().unwrap(), BATCH);
    }

    #[tokio::test]
    async fn total_hits_is_exact_when_every_candidate_was_checked() {
        let s = service(120, &[5, 70, 119]);
        let Decision::Answer(r) = s
            .search(&Credentials::default(), &search("x"))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(r.total_hits, 3);
        assert_eq!(r.results.len(), 3);
    }

    #[tokio::test]
    async fn checking_stops_at_the_candidate_cap() {
        let s = service(1000, &[]);
        s.search(&Credentials::default(), &search("x"))
            .await
            .unwrap();
        assert_eq!(*s.access.checks.lock().unwrap(), MAX_CANDIDATES);
    }

    #[tokio::test]
    async fn filters_the_index_cannot_apply_go_to_wiki_js() {
        let s = service(3, &[0]);
        let c = Credentials::default();
        let mut empty = search("  ");
        assert_eq!(s.search(&c, &empty).await.unwrap(), Decision::Passthrough);
        empty.query = None;
        assert_eq!(s.search(&c, &empty).await.unwrap(), Decision::Passthrough);
        for set in [
            |p: &mut SearchParams| p.path = Some("docs".into()),
            |p: &mut SearchParams| p.editor = Some("markdown".into()),
            |p: &mut SearchParams| p.publish_state = Some("draft".into()),
            |p: &mut SearchParams| p.creator_id = Some("u".into()),
            |p: &mut SearchParams| p.author_id = Some("u".into()),
            |p: &mut SearchParams| p.order_by = Some("title".into()),
            |p: &mut SearchParams| p.order_by_direction = Some("asc".into()),
            |p: &mut SearchParams| p.limit = Some(0),
            |p: &mut SearchParams| p.limit = Some(101),
            |p: &mut SearchParams| p.tags_match = Some("some".into()),
            |p: &mut SearchParams| p.query = Some("x".repeat(2049)),
        ] {
            let mut p = search("x");
            set(&mut p);
            assert_eq!(s.search(&c, &p).await.unwrap(), Decision::Passthrough);
        }
        assert_eq!(*s.access.checks.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn site_locale_and_tags_become_index_filters() {
        let s = service(1, &[0]);
        let mut p = search("x");
        p.locales = Some("en, fr".into());
        p.tags = Some("a,b\"c".into());
        s.search(&Credentials::default(), &p).await.unwrap();
        p.tags_match = Some("any".into());
        s.search(&Credentials::default(), &p).await.unwrap();
        let asked = s.candidates.asked.lock().unwrap();
        assert_eq!(
            asked[0].filter,
            r#"siteId = "site-1" AND locale IN ["en", "fr"] AND tags = "a" AND tags = "b\"c""#
        );
        assert_eq!(
            asked[1].filter,
            r#"siteId = "site-1" AND locale IN ["en", "fr"] AND tags IN ["a", "b\"c"]"#
        );
        assert_eq!(asked[0].attributes, SEARCH_ATTRIBUTES);
    }

    #[tokio::test]
    async fn suggest_matches_titles_and_paths_in_one_locale() {
        let s = service(30, &[2, 4, 6, 8, 10, 12, 14, 16, 18, 20]);
        let params = SuggestParams {
            query: Some("x".into()),
            locale: Some("en".into()),
            limit: Some(3),
        };
        let Decision::Answer(r) = s.suggest(&Credentials::default(), &params).await.unwrap() else {
            panic!()
        };
        let got: Vec<_> = r.results.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(got, vec!["p2", "p4", "p6"]);
        let asked = s.candidates.asked.lock().unwrap();
        assert_eq!(asked[0].attributes, SUGGEST_ATTRIBUTES);
        assert_eq!(asked[0].filter, r#"siteId = "site-1" AND locale = "en""#);
    }

    #[tokio::test]
    async fn suggest_without_query_or_locale_goes_to_wiki_js() {
        let s = service(1, &[0]);
        let c = Credentials::default();
        let no_locale = SuggestParams {
            query: Some("x".into()),
            ..Default::default()
        };
        assert_eq!(
            s.suggest(&c, &no_locale).await.unwrap(),
            Decision::Passthrough
        );
        let no_query = SuggestParams {
            locale: Some("en".into()),
            ..Default::default()
        };
        assert_eq!(
            s.suggest(&c, &no_query).await.unwrap(),
            Decision::Passthrough
        );
        let too_many = SuggestParams {
            query: Some("x".into()),
            locale: Some("en".into()),
            limit: Some(21),
        };
        assert_eq!(
            s.suggest(&c, &too_many).await.unwrap(),
            Decision::Passthrough
        );
    }
}
