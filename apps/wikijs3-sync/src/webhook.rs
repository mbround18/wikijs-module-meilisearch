//! `POST /webhook`, the endpoint a Wiki.js 3 webhook delivers page events to.
//! Wiki.js sends the webhook's "Authorization header" setting verbatim; it
//! must equal `Bearer <WEBHOOK_TOKEN>`.

use crate::sync::{DocumentSink, PageSource, Syncer, WebhookEvent};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::post;
use axum::{Json, Router};
use secrecy::{ExposeSecret, SecretString};
use std::sync::Arc;
use subtle::ConstantTimeEq;

pub struct WebhookState<S, D> {
    pub syncer: Syncer<S, D>,
    pub token: SecretString,
}

pub fn router<S, D>(state: Arc<WebhookState<S, D>>) -> Router
where
    S: PageSource + 'static,
    D: DocumentSink + 'static,
{
    Router::new()
        .route("/webhook", post(receive::<S, D>))
        .with_state(state)
}

fn authorized(headers: &HeaderMap, token: &SecretString) -> bool {
    let expected = format!("Bearer {}", token.expose_secret());
    headers
        .get(header::AUTHORIZATION)
        .is_some_and(|got| bool::from(got.as_bytes().ct_eq(expected.as_bytes())))
}

async fn receive<S, D>(
    State(state): State<Arc<WebhookState<S, D>>>,
    headers: HeaderMap,
    Json(event): Json<WebhookEvent>,
) -> StatusCode
where
    S: PageSource,
    D: DocumentSink,
{
    if !authorized(&headers, &state.token) {
        return StatusCode::UNAUTHORIZED;
    }
    match state.syncer.apply(&event).await {
        Ok(outcome) => {
            tracing::info!(event = %event.event, id = ?event.data.id, ?outcome, "webhook applied");
            StatusCode::NO_CONTENT
        }
        Err(err) => {
            // A non-2xx answer makes Wiki.js retry the delivery with backoff.
            tracing::warn!(event = %event.event, id = ?event.data.id, error = %err, "webhook failed");
            StatusCode::BAD_GATEWAY
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        h
    }

    #[test]
    fn accepts_only_the_exact_bearer_token() {
        let token = SecretString::from("s3cret");
        assert!(authorized(&headers("Bearer s3cret"), &token));
        assert!(!authorized(&headers("Bearer wrong"), &token));
        assert!(!authorized(&headers("s3cret"), &token));
        assert!(!authorized(&HeaderMap::new(), &token));
    }
}
