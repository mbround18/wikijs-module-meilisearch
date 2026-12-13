# Wiki.js 3.x: keeping a Meilisearch index with wikijs3-sync

Wiki.js 3 has no search modules: its search is built into PostgreSQL, so the
2.x module cannot be installed. Instead, `wikijs3-sync` is a small service
that runs next to Wiki.js and keeps a Meilisearch index of your pages up to
date.

> Wiki.js 3's own search box still searches PostgreSQL. The index this
> service keeps is for Meilisearch-powered search elsewhere, for example a
> search page, another app, or a future search integration.

## How it works

- Wiki.js sends a **webhook** to the service whenever a page is created,
  edited, moved or deleted. The service reads the page through the Wiki.js
  API and updates the index.
- At startup, and every hour by default, the service **re-syncs every page**
  and removes documents whose page is gone. This catches any webhook that
  Wiki.js gave up delivering.

## What gets indexed

| Page | Indexed |
| --- | --- |
| Published | Yes, with its content |
| Password-protected | Title and description only, like Wiki.js's own search |
| Draft or scheduled | No |
| Marked "not searchable" | No |

The index does not know who may read which page. Pages that Wiki.js page
rules hide from some readers are still indexed, so do not expose the index
to readers directly unless every published page is public.

## Setup

1. **Turn on the API** in Wiki.js: Administration → API.
2. **Create an API key** (Administration → API keys) for a group that can
   read every page you want searchable, such as Administrators.
3. **Run the service** with these environment variables:

   | Variable | Example | Meaning |
   | --- | --- | --- |
   | `WIKI_URL` | `http://wikijs:3000` | Wiki.js, as the service reaches it |
   | `WIKI_API_KEY` | | The key from step 2 |
   | `WIKI_SITE_ID` | | Optional; defaults to the site served at `WIKI_URL` |
   | `MEILI_HOST` | `http://meilisearch:7700` | Meilisearch |
   | `MEILI_API_KEY` | | A key that can manage the index (see the README) |
   | `MEILI_INDEX` | `wiki_index` | Index name |
   | `WEBHOOK_TOKEN` | | A long random secret you choose |
   | `REBUILD_INTERVAL_SECS` | `3600` | Seconds between full re-syncs; `0` syncs only at startup |
   | `PORT` | `8080` | Listen port |

   Secrets can also be given as files (`WIKI_API_KEY_FILE`, ...).

4. **Add a webhook** in Wiki.js (Administration → Webhooks):
   - URL: `http://<service>:8080/webhook`
   - Events: page create, page edit, page rename, page delete
   - Authorization header: `Bearer <WEBHOOK_TOKEN>`

The service reports ready on `/readyz` once its first full sync is done;
`/healthz` is its liveness check.

### Docker Compose example

```yaml
services:
  wikijs3-sync:
    image: wikijs3-sync # build: apps/wikijs3-sync/Dockerfile
    environment:
      WIKI_URL: http://wikijs:3000
      WIKI_API_KEY_FILE: /run/secrets/wiki_api_key
      MEILI_HOST: http://meilisearch:7700
      MEILI_API_KEY_FILE: /run/secrets/meili_api_key
      WEBHOOK_TOKEN_FILE: /run/secrets/webhook_token
    secrets: [wiki_api_key, meili_api_key, webhook_token]
```
