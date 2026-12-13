//! The two search-box routes. Route only these paths to this service from
//! your ingress; everything else stays on Wiki.js:
//!   GET /_api/sites/{siteId}/pages/search
//!   GET /_api/sites/{siteId}/pages/suggest
//! Every response carries `x-search-engine: meilisearch` or `wikijs`.

use crate::gateway::WikiGateway;
use crate::search::{CandidateSource, Credentials, Decision, PageAccess, SearchService};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::Arc;

pub const ENGINE_HEADER: &str = "x-search-engine";

pub struct SearchState<C, A> {
    pub service: SearchService<C, A>,
    pub wiki: Arc<WikiGateway>,
    /// Runtime switch (`SEARCH_ENABLED`): off, every request goes to Wiki.js.
    pub enabled: bool,
}

pub fn router<C, A>(state: Arc<SearchState<C, A>>) -> Router
where
    C: CandidateSource + 'static,
    A: PageAccess + 'static,
{
    Router::new()
        .route("/_api/sites/{site_id}/pages/search", get(search::<C, A>))
        .route("/_api/sites/{site_id}/pages/suggest", get(suggest::<C, A>))
        .with_state(state)
}

fn credentials(headers: &HeaderMap) -> Credentials {
    let get = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
            .map(str::to_owned)
    };
    Credentials {
        cookie: get(header::COOKIE),
        authorization: get(header::AUTHORIZATION),
    }
}

fn tagged(mut res: Response, engine: &'static str) -> Response {
    res.headers_mut()
        .insert(ENGINE_HEADER, HeaderValue::from_static(engine));
    res
}

async fn relay<C, A>(
    state: &SearchState<C, A>,
    path: &str,
    query: Option<&str>,
    creds: &Credentials,
) -> Response {
    let target = match query {
        Some(q) if !q.is_empty() => format!("{path}?{q}"),
        _ => path.to_owned(),
    };
    match state.wiki.relay(&target, creds).await {
        Ok(r) => {
            let mut res = Response::new(Body::from(r.body));
            *res.status_mut() = StatusCode::from_u16(r.status).unwrap_or(StatusCode::BAD_GATEWAY);
            if let Some(ct) = r
                .content_type
                .and_then(|ct| HeaderValue::from_str(&ct).ok())
            {
                res.headers_mut().insert(header::CONTENT_TYPE, ct);
            }
            tagged(res, "wikijs")
        }
        Err(err) => {
            tracing::warn!(error = %err, "Wiki.js search fallback failed");
            tagged(StatusCode::BAD_GATEWAY.into_response(), "wikijs")
        }
    }
}

/// Shared flow: answer from Meilisearch when the service can, otherwise (or
/// on any error) let Wiki.js answer, so the search box keeps working.
async fn answer<C, A, P, R, F, Fut>(
    state: &SearchState<C, A>,
    site_id: &str,
    route: &str,
    query: Option<String>,
    headers: &HeaderMap,
    run: F,
) -> Response
where
    P: DeserializeOwned,
    R: Serialize,
    F: FnOnce(Credentials, P) -> Fut,
    Fut: Future<Output = Result<Decision<R>, crate::sync::BoxError>>,
    C: CandidateSource,
    A: PageAccess,
{
    // The id is put back into a URL below; only a plain id may be.
    if site_id.is_empty()
        || !site_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return tagged(StatusCode::NOT_FOUND.into_response(), "wikijs3-sync");
    }
    let creds = credentials(headers);
    let path = format!("/_api/sites/{site_id}/pages/{route}");
    if !state.enabled || site_id != state.service.site_id() {
        return relay(state, &path, query.as_deref(), &creds).await;
    }
    let Ok(params) = serde_urlencoded::from_str::<P>(query.as_deref().unwrap_or_default()) else {
        // Let Wiki.js produce its own validation error.
        return relay(state, &path, query.as_deref(), &creds).await;
    };
    match run(creds.clone(), params).await {
        Ok(Decision::Answer(body)) => tagged(axum::Json(body).into_response(), "meilisearch"),
        Ok(Decision::Passthrough) => relay(state, &path, query.as_deref(), &creds).await,
        Err(err) => {
            tracing::warn!(error = %err, route, "Meilisearch search failed; using Wiki.js");
            relay(state, &path, query.as_deref(), &creds).await
        }
    }
}

async fn search<C: CandidateSource, A: PageAccess>(
    State(state): State<Arc<SearchState<C, A>>>,
    Path(site_id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    answer(
        &state,
        &site_id,
        "search",
        query,
        &headers,
        |creds, params| async {
            let creds = creds;
            let params = params;
            state.service.search(&creds, &params).await
        },
    )
    .await
}

async fn suggest<C: CandidateSource, A: PageAccess>(
    State(state): State<Arc<SearchState<C, A>>>,
    Path(site_id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    answer(
        &state,
        &site_id,
        "suggest",
        query,
        &headers,
        |creds, params| async {
            let creds = creds;
            let params = params;
            state.service.suggest(&creds, &params).await
        },
    )
    .await
}
