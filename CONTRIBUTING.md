# Contributing

## Layout

A Cargo workspace with one shared core and one adapter per Wiki.js major:

| Path | What it is |
| --- | --- |
| `crates/meili-core` | The Meilisearch side: page model, index setup, search, upsert and delete. Knows nothing about how Wiki.js reaches it. |
| `apps/wikijs2-module` | Wiki.js 2.x search module: a `wasm-bindgen` wrapper over the core plus `engine.js` and `definition.yml`, built into `pkg/` by `wasm-pack`. |
| `apps/wikijs3-sync` | Wiki.js 3.x service: receives page webhooks, reads pages through the Wiki.js REST API and keeps the index in step, with a full reconcile at startup and on a timer. It also answers the search box's two routes (`search.rs`, `search_routes.rs`). |

Why two adapters: Wiki.js 2 loads search modules from
`/wiki/server/modules/search/`, while Wiki.js 3 has no search modules at all
(search is PostgreSQL full-text search, hard-wired in
`backend/models/search.ts`). Webhooks plus the REST API are the supported way
to follow its pages.

`meilisearch-sdk`'s `futures-unsend` feature is needed on wasm32 only, so the
2.x module enables the core's `unsend` feature for that target alone; native
members keep `Send` futures.

`wikijs3-sync` uses the shared `mbr-*` crates from the private
`mbround18-shared` repository (server, hardening layers, health, config,
telemetry), pinned by tag. Building it needs GitHub access: locally your git
credentials, and in Docker a token passed as a BuildKit secret (see
`apps/wikijs3-sync/Dockerfile`).

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p wiki_meilisearch -p wikijs-meili-core --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace
```

`Cargo.lock` is committed: the repo ships the `wikijs3-sync` binary, and its
image builds from the lockfile.

## Build output

`make build` runs `make gc` first, which keeps `target/` and the Docker build
cache from growing without bound and never fails the build:

| Step | Removes | Tuning |
| --- | --- | --- |
| `cargo sweep` | `target/` output older than `GC_DAYS` (needs `cargo install cargo-sweep --locked`) | `GC_DAYS` (14) |
| `scripts/gc-incremental.sh` | old incremental builds per crate | `GC_INCREMENTAL_KEEP` (2), `GC_INCREMENTAL_MAX_MB` (20480) |
| `scripts/gc-build-dir.sh` | `target/<profile>/build/<crate>/<hash>/` dirs untouched for `GC_DAYS`, which cargo-sweep 0.8 misses | `GC_DAYS` |
| `docker builder prune` | build cache above the cap, least recently used first | `GC_DOCKER_KEEP` (40GB) |

Both scripts skip a profile while cargo is building it, and take `--dry-run`.
`gc-incremental.sh` is copied from the `mbr-gen` template;
`gc-build-dir.sh` is a local stand-in until the template ships one.

## End-to-end tests

The Playwright suites in `e2e/` run against real Wiki.js instances.

Requirements: Rust with the `wasm32-unknown-unknown` target and `wasm-pack`
(`make setup`), Node with `pnpm`, Docker, and for the 3.x run either
`GH_TOKEN` or a signed-in `gh` CLI (to build `wikijs3-sync`).

```sh
make e2e         # both
make e2e-wiki2   # Wiki.js 2.x: the WASM module
make e2e-wiki3   # Wiki.js 3.x: the wikijs3-sync service
```

Each target starts a fresh stack, runs its suite and removes the stack.

| Run | Stack | Ports |
| --- | --- | --- |
| 2.x | `e2e/docker-compose.yml`: Wiki.js 2 (SQLite) with `pkg/` mounted, Meilisearch | 3100, 7800 |
| 3.x | `e2e/docker-compose.wiki3.yml`: Wiki.js 3, PostgreSQL, Meilisearch, `wikijs3-sync`, and an nginx ingress (`nginx.wiki3.conf`) routing the search box to it | 3200 (Wiki.js direct), 3300 (through the ingress), 7900, 8090 |

To iterate on one spec against a running stack:

```sh
docker compose -f e2e/docker-compose.yml up -d --wait
pnpm --filter e2e test tests/indexing.spec.ts
docker compose -f e2e/docker-compose.yml down --volumes
```

For 3.x, start `postgres wikijs meilisearch` from `docker-compose.wiki3.yml`
and run `pnpm --filter e2e test:wiki3`; its global setup starts the sync
service itself.

### 2.x (`playwright.config.ts`, `tests/`)

Global setup completes the Wiki.js setup wizard, then enables the Meilisearch
engine over GraphQL.

| Spec | Covers |
| --- | --- |
| `engine.spec.ts` | Wiki.js discovers the module; activation creates the index |
| `indexing.spec.ts` | create, update and delete are mirrored; unpublished pages are skipped |
| `search-ui.spec.ts` | the header search box returns and opens an indexed page |

Wiki.js 2 rate-limits logins, so specs use the admin token from global setup
(`adminToken()`) instead of logging in themselves.

### 3.x (`playwright.wiki3.config.ts`, `tests-wiki3/`)

Global setup signs in as the admin that `ADMIN_EMAIL`/`ADMIN_PASS` created,
turns the API on, issues an API key and a webhook, then starts
`wikijs3-sync` with that key and waits for `/readyz` (first full sync done).
Pages are written with the admin session: Wiki.js 3 refuses page writes from
API keys.

| Spec | Covers |
| --- | --- |
| `sync.spec.ts` | create, edit, move, unpublish, republish and delete reach the index through webhooks; drafts are never indexed |
| `reconcile.spec.ts` | restarting the service re-indexes pages and removes a stale document |
| `search.spec.ts` | through the ingress: search and suggestions come from Meilisearch (a misspelling still matches), a page hidden from guests by a group rule never reaches a guest, unsupported filters and invalid requests are answered by Wiki.js, and the header search box works end to end |

#### Search-box design notes

- Meilisearch ranks; Wiki.js decides visibility. Each candidate is fetched
  from `GET /_api/sites/:siteId/pages/:id` with the caller's cookie or
  `Authorization` header, and only a 200 counts. This reuses every Wiki.js
  rule (group page rules, publish windows, `isSearchable`) without
  reimplementing them, at the cost of one Wiki.js request per candidate
  (16 in flight, at most 300 per search).
- Response fields come from that per-caller page answer, never from the
  index, so a stale document cannot leak an old title.
- Anything the index cannot answer identically is passed to Wiki.js as-is,
  including requests Wiki.js would reject, so its validation errors stay its
  own. Every response carries `x-search-engine`.
- `SEARCH_ENABLED` is the runtime switch.
