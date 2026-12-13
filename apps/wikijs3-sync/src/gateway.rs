//! Calls to Wiki.js made on behalf of a search-box caller: the per-page
//! access check, and passing a request through unchanged.

use crate::search::{Credentials, PageAccess, VisiblePage};
use crate::sync::BoxError;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE};
use reqwest::{Client, RequestBuilder, StatusCode};

pub struct WikiGateway {
    http: Client,
    base: String,
    site_id: String,
}

/// A Wiki.js response relayed as-is.
pub struct Relayed {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl WikiGateway {
    pub fn new(wiki_url: &str, site_id: String) -> Result<Self, BoxError> {
        let http = Client::builder()
            .user_agent(concat!("wikijs3-sync/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base: wiki_url.trim_end_matches('/').to_owned(),
            site_id,
        })
    }

    fn as_caller(&self, req: RequestBuilder, creds: &Credentials) -> RequestBuilder {
        let req = match &creds.cookie {
            Some(cookie) => req.header(COOKIE, cookie),
            None => req,
        };
        match &creds.authorization {
            Some(auth) => req.header(AUTHORIZATION, auth),
            None => req,
        }
    }

    /// `GET {wiki}{path_and_query}` as the caller, relayed unchanged.
    pub async fn relay(
        &self,
        path_and_query: &str,
        creds: &Credentials,
    ) -> Result<Relayed, BoxError> {
        let res = self
            .as_caller(
                self.http.get(format!("{}{path_and_query}", self.base)),
                creds,
            )
            .send()
            .await?;
        let status = res.status().as_u16();
        let content_type = res
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = res.bytes().await?.to_vec();
        Ok(Relayed {
            status,
            content_type,
            body,
        })
    }
}

impl PageAccess for WikiGateway {
    /// Wiki.js answers 404 for a page the caller may not read or that is not
    /// live for them (403 when a path is given; neither here), so anything
    /// but 200 means "not for this caller".
    async fn page_as(
        &self,
        creds: &Credentials,
        id: &str,
    ) -> Result<Option<VisiblePage>, BoxError> {
        let url = format!("{}/_api/sites/{}/pages/{id}", self.base, self.site_id);
        let res = self.as_caller(self.http.get(url), creds).send().await?;
        match res.status() {
            StatusCode::OK => Ok(Some(res.json().await?)),
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => Ok(None),
            other => Err(format!("Wiki.js answered {other} for page {id}").into()),
        }
    }
}

impl<T: PageAccess> PageAccess for std::sync::Arc<T> {
    async fn page_as(
        &self,
        creds: &Credentials,
        id: &str,
    ) -> Result<Option<VisiblePage>, BoxError> {
        (**self).page_as(creds, id).await
    }
}
