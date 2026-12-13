# Contributing

## End-to-end tests

The Playwright suite in `e2e/` runs the built module inside a real Wiki.js 2.x
next to Meilisearch, and checks what ends up in the index.

Requirements: Rust with the `wasm32-unknown-unknown` target and `wasm-pack`
(`make setup`), Node with `pnpm`, and Docker.

```sh
make e2e
```

This builds `pkg/`, installs Playwright and Chromium, starts a fresh stack from
`e2e/docker-compose.yml` (Wiki.js on port 3100, Meilisearch on 7800), runs the
suite and removes the stack. Override the ports with `E2E_WIKI_PORT` and
`E2E_MEILI_PORT`; the specs read `E2E_WIKI_URL` and `E2E_MEILI_URL`.

To iterate on one spec against a running stack:

```sh
docker compose -f e2e/docker-compose.yml up -d --wait
pnpm --filter e2e test tests/indexing.spec.ts
docker compose -f e2e/docker-compose.yml down --volumes
```

Global setup completes the Wiki.js setup wizard on a fresh instance, then
enables the Meilisearch engine. Specs share that one instance and run serially:

| Spec | Covers |
| --- | --- |
| `engine.spec.ts` | Wiki.js discovers the module; activation creates the index |
| `indexing.spec.ts` | create, update and delete are mirrored; unpublished pages are skipped |
| `search-ui.spec.ts` | the header search box returns and opens an indexed page |

Wiki.js rate-limits logins, so specs use the admin token from global setup
(`adminToken()`) instead of logging in themselves.
