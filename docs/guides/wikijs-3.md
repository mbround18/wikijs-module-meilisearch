# Wiki.js 3.x: Meilisearch search with wikijs3-sync

Wiki.js 3 has no search modules: its search is built into PostgreSQL, so the
2.x module cannot be installed. Instead, `wikijs3-sync` is a small service
that runs next to Wiki.js. It keeps a Meilisearch index of your pages up to
date and, once your reverse proxy sends it the search box's requests,
answers Wiki.js's search box from that index.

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
to readers directly unless every published page is public. The search box
integration below checks every result with Wiki.js before showing it.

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

## Using it for Wiki.js's search box

Wiki.js 3's search box asks two API routes for results. Point those two at
`wikijs3-sync` in your reverse proxy, and leave everything else on Wiki.js:

| Route | Used for |
| --- | --- |
| `GET /_api/sites/{siteId}/pages/suggest` | Suggestions as you type in the header |
| `GET /_api/sites/{siteId}/pages/search` | The search page (`/_search`) |

An nginx example (the full file is
[`e2e/nginx.wiki3.conf`](../../e2e/nginx.wiki3.conf)):

```nginx
location ~ ^/_api/sites/[^/]+/pages/(search|suggest)$ {
    proxy_pass http://wikijs3-sync:8080;
    proxy_set_header Host $http_host;
}

location / {
    proxy_pass http://wikijs:3000;
    # plus the usual websocket headers
}
```

**What readers get:** results ranked by Meilisearch, with typo tolerance,
so `lighthuose` finds "lighthouse".

**Who sees what:** Meilisearch only ranks. For each result, the service asks
Wiki.js for that page *as the reader*, with their own session or API key,
and drops any page Wiki.js would not show them. Titles and icons in the
results come from that same answer, so they are always current. Up to 300
candidates are checked per search, so for a reader who can see very few of
many matches, the total shown can be lower than the true count.

**When Wiki.js answers instead:** anything the index cannot answer the same
way goes to Wiki.js unchanged:

- a search with a path, editor, publish state or author filter, or sorted by
  anything but relevance;
- an empty search (tags only), or one Wiki.js would reject as invalid;
- any error reaching Meilisearch.

**Differences from Wiki.js's own search:**

- Only published pages are indexed, so editors do not find their drafts
  from the search box. Filtering by publish state still finds them, because
  Wiki.js answers that.
- Results have no highlighted excerpt.

**Turning it off:** set `SEARCH_ENABLED=false` and restart the service. Every
search-box request then goes straight to Wiki.js. To take the service out of
the path entirely, remove the route from your reverse proxy.

Every response carries an `x-search-engine` header, `meilisearch` or
`wikijs`, saying which one answered.
