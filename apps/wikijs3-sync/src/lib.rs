//! Keeps a Meilisearch index of a Wiki.js 3 wiki, driven by its page
//! webhooks plus a periodic full reconcile through its REST API, and
//! optionally answers Wiki.js's search box from that index.

pub mod document;
pub mod gateway;
pub mod index;
pub mod search;
pub mod search_routes;
pub mod sync;
pub mod webhook;
pub mod wiki;
