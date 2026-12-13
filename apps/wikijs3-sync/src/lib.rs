//! Keeps a Meilisearch index of a Wiki.js 3 wiki, driven by its page
//! webhooks plus a periodic full reconcile through its REST API.

pub mod document;
pub mod index;
pub mod sync;
pub mod webhook;
pub mod wiki;
