//! Which Wiki.js 3 pages are indexed, and what of them.

use serde::{Deserialize, Serialize};

/// A page as `GET /_api/sites/:siteId/pages/:id?withContent=true` returns it,
/// limited to the fields the index needs.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub path: String,
    pub hash: String,
    pub locale: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    pub publish_state: String,
    pub is_searchable: bool,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub content: Option<String>,
    pub content_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// The Meilisearch document for one page, keyed by the page's UUID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wiki3Document {
    pub id: String,
    pub site_id: String,
    pub path: String,
    pub hash: String,
    pub locale: String,
    pub title: String,
    pub description: String,
    pub content: String,
    pub content_type: String,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Wiki3Document {
    /// The document for a page, or `None` when the page must not be in the
    /// index: anything not published (drafts and scheduled pages) and pages
    /// marked as not searchable. A password-protected page is indexed on its
    /// title and description only, as Wiki.js's own search does.
    pub fn from_page(site_id: &str, page: Page) -> Option<Self> {
        if page.publish_state != "published" || !page.is_searchable {
            return None;
        }
        let protected = page.is_locked || page.password.as_deref().is_some_and(|p| !p.is_empty());
        Some(Self {
            id: page.id,
            site_id: site_id.to_owned(),
            path: page.path,
            hash: page.hash,
            locale: page.locale,
            title: page.title,
            description: page.description.unwrap_or_default(),
            content: if protected {
                String::new()
            } else {
                page.content.unwrap_or_default()
            },
            content_type: page.content_type,
            tags: page.tags,
            created_at: page.created_at,
            updated_at: page.updated_at,
        })
    }
}

#[cfg(test)]
pub(crate) fn page(id: &str) -> Page {
    Page {
        id: id.to_owned(),
        path: format!("docs/{id}"),
        hash: "abc123".to_owned(),
        locale: "en".to_owned(),
        title: "Title".to_owned(),
        description: Some("Description".to_owned()),
        publish_state: "published".to_owned(),
        is_searchable: true,
        password: None,
        is_locked: false,
        content: Some("Body text".to_owned()),
        content_type: "markdown".to_owned(),
        tags: vec!["guide".to_owned()],
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-02T00:00:00.000Z".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_searchable_page_is_indexed_with_its_content() {
        let doc = Wiki3Document::from_page("site-1", page("p1")).unwrap();
        assert_eq!(doc.id, "p1");
        assert_eq!(doc.site_id, "site-1");
        assert_eq!(doc.content, "Body text");
        assert_eq!(doc.tags, vec!["guide"]);
    }

    #[test]
    fn drafts_and_scheduled_pages_are_not_indexed() {
        for state in ["draft", "scheduled"] {
            let mut p = page("p1");
            p.publish_state = state.to_owned();
            assert_eq!(Wiki3Document::from_page("s", p), None, "{state}");
        }
    }

    #[test]
    fn unsearchable_page_is_not_indexed() {
        let mut p = page("p1");
        p.is_searchable = false;
        assert_eq!(Wiki3Document::from_page("s", p), None);
    }

    #[test]
    fn password_protected_page_keeps_title_but_not_content() {
        let mut locked = page("p1");
        locked.is_locked = true;
        let mut with_password = page("p2");
        with_password.password = Some("secret".to_owned());
        for p in [locked, with_password] {
            let doc = Wiki3Document::from_page("s", p).unwrap();
            assert_eq!(doc.title, "Title");
            assert_eq!(doc.content, "");
        }
    }

    #[test]
    fn deserializes_the_wiki_api_shape() {
        let json = r#"{"id":"c56e4e62-eb12-448e-910f-8c15850c25cd","path":"probe/one",
            "hash":"40e331fa45aa0","locale":"en","title":"Probe one","description":"",
            "publishState":"published","isSearchable":true,"password":null,"isLocked":false,
            "contentType":"markdown","editor":"markdown","tags":[],
            "content":"hello","render":"","createdAt":"2026-12-13T08:13:11.577Z",
            "updatedAt":"2026-12-13T08:13:11.577Z","unknownField":1}"#;
        let p: Page = serde_json::from_str(json).unwrap();
        assert_eq!(p.content.as_deref(), Some("hello"));
        assert!(Wiki3Document::from_page("s", p).is_some());
    }
}
