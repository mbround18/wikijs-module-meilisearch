//! Wiki.js pages in a Meilisearch index, independent of how Wiki.js reaches
//! us: the 2.x WASM module and the 3.x webhook service both drive this.

mod index;
mod page;
mod query;

pub use index::{Error, Hit, Query, SearchIndex};
pub use page::{RenamedWikiPage, WikiPage};
pub use query::{PageSearchResponse, SerializableSearchResult};
