//! Wiki.js 2.x search module: a WASM wrapper around `wikijs-meili-core`,
//! called from `engine.js`, which Wiki.js loads from
//! `/wiki/server/modules/search/meilisearch/`.

mod logger;

use logger::WasmLogger;
use serde_wasm_bindgen::{from_value, to_value};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::*;
use wikijs_meili_core::{PageSearchResponse, RenamedWikiPage, SearchIndex, WikiPage};

#[wasm_bindgen]
pub struct WikiSearchEngine {
    index: SearchIndex,
}

fn log_and_return_js_error<E: std::fmt::Display>(message: &str, error: E) -> JsValue {
    log::error!("{}: {}", message, error);
    JsValue::from_str(&format!("{}: {}", message, error))
}

fn js_error(error: wikijs_meili_core::Error) -> JsValue {
    log::error!("{}", error);
    JsValue::from_str(&error.to_string())
}

/// Wiki.js passes either a page or, for a rename, a page with its destination.
fn page_from_js(page: &JsValue) -> Result<WikiPage, JsValue> {
    from_value::<RenamedWikiPage>(page.clone())
        .map(WikiPage::from)
        .or_else(|_e| {
            from_value::<WikiPage>(page.clone())
                .map_err(|inner_e| log_and_return_js_error("Error deserializing page", inner_e))
        })
}

#[wasm_bindgen]
impl WikiSearchEngine {
    #[wasm_bindgen(constructor)]
    pub fn new(
        meilisearch_host: String,
        meilisearch_api_key: String,
        base_index_name: String,
        _timeout: u64,
    ) -> Result<WikiSearchEngine, JsValue> {
        WasmLogger::init("meilisearch::WikiSearchEngine");

        let index = SearchIndex::new(
            meilisearch_host,
            meilisearch_api_key,
            base_index_name.clone(),
        )
        .map_err(js_error)?;

        log::info!(
            "WikiSearchEngine created with base index: {}",
            base_index_name
        );

        Ok(WikiSearchEngine { index })
    }

    #[wasm_bindgen]
    pub async fn healthcheck(&self) -> Result<(), JsValue> {
        log::info!("Health checking search engine");
        self.index.health().await.map_err(js_error)
    }

    #[wasm_bindgen]
    pub async fn activated(&self) -> Result<(), JsValue> {
        log::info!("Activating search engine");
        self.index
            .ensure_ready(gloo_timers::future::sleep)
            .await
            .map_err(js_error)
    }

    #[wasm_bindgen]
    pub async fn suggest(&self, q: &str) -> Result<JsValue, JsValue> {
        log::info!("Suggesting query: {}", q);
        let results = self.index.search(q).await.map_err(js_error)?;
        log::info!("Suggestion results found: {}", results.hits.len());
        to_value(&PageSearchResponse::from(results))
            .map_err(|e| log_and_return_js_error("Error serializing results", e))
    }

    #[wasm_bindgen]
    pub async fn query(&self, q: &str) -> Result<JsValue, JsValue> {
        log::info!("Querying: {}", q);
        let results = self.index.search(q).await.map_err(js_error)?;
        log::info!("Query results found: {}", results.hits.len());
        to_value(&PageSearchResponse::from(results))
            .map_err(|e| log_and_return_js_error("Error serializing query results", e))
    }

    #[wasm_bindgen]
    pub async fn created(&self, page: &JsValue) -> Result<(), JsValue> {
        let page = page_from_js(page)?;
        self.index.upsert(&page).await.map_err(js_error)
    }

    #[wasm_bindgen]
    pub async fn updated(&self, page: &JsValue) -> Result<(), JsValue> {
        let page = page_from_js(page)?;
        self.index.upsert(&page).await.map_err(js_error)
    }

    #[wasm_bindgen]
    pub async fn deleted(&self, page: &JsValue) -> Result<(), JsValue> {
        let page = page_from_js(page)?;
        self.index.delete(page.id).await.map_err(js_error)
    }
}
