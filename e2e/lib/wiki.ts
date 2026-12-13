// Helpers that drive Wiki.js 2.x through its GraphQL API and read Meilisearch
// directly, so specs can assert on what the module actually indexed.

export const WIKI_URL = process.env.E2E_WIKI_URL ?? "http://localhost:3100";
export const MEILI_URL = process.env.E2E_MEILI_URL ?? "http://localhost:7800";
export const MEILI_KEY = "e2e-master-key";
export const INDEX_NAME = "wiki_index";

export const ADMIN = {
  email: "admin@example.com",
  password: "e2e-admin-password",
};

type GqlResult = { succeeded: boolean; message: string };

export async function gql<T>(
  query: string,
  variables: Record<string, unknown> = {},
  jwt?: string,
): Promise<T> {
  const res = await fetch(`${WIKI_URL}/graphql`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      ...(jwt ? { authorization: `Bearer ${jwt}` } : {}),
    },
    body: JSON.stringify({ query, variables }),
  });
  const body = (await res.json()) as { data?: T; errors?: unknown };
  if (body.errors || !body.data) {
    throw new Error(`GraphQL error: ${JSON.stringify(body.errors ?? body)}`);
  }
  return body.data;
}

function assertOk(result: GqlResult, what: string): void {
  if (!result.succeeded) throw new Error(`${what} failed: ${result.message}`);
}

export async function login(): Promise<string> {
  const data = await gql<{
    authentication: {
      login: { responseResult: GqlResult; jwt: string | null };
    };
  }>(
    `mutation ($u: String!, $p: String!) {
      authentication { login(username: $u, password: $p, strategy: "local") {
        responseResult { succeeded message } jwt
      } }
    }`,
    { u: ADMIN.email, p: ADMIN.password },
  );
  const { responseResult, jwt } = data.authentication.login;
  assertOk(responseResult, "login");
  if (!jwt) throw new Error("login returned no jwt");
  return jwt;
}

/** The admin token from global setup. Wiki.js rate-limits logins, so specs
 * reuse this instead of logging in themselves. */
export function adminToken(): string {
  const jwt = process.env.E2E_ADMIN_JWT;
  if (!jwt) throw new Error("E2E_ADMIN_JWT not set; global setup did not run");
  return jwt;
}

type EngineConfig = { key: string; value: string };
type Engine = { key: string; isEnabled: boolean; config: EngineConfig[] };

export async function searchEngines(jwt: string): Promise<Engine[]> {
  const data = await gql<{ search: { searchEngines: Engine[] } }>(
    `{ search { searchEngines { key isEnabled config { key value } } } }`,
    {},
    jwt,
  );
  return data.search.searchEngines;
}

/** Enable the Meilisearch engine (and only it), as the admin Search page does. */
export async function enableMeilisearch(jwt: string): Promise<void> {
  const settings: Record<string, unknown> = {
    meilisearchHost: "http://meilisearch:7700",
    meilisearchApiKey: MEILI_KEY,
    indexName: INDEX_NAME,
    timeout: 5000,
  };
  const engines = (await searchEngines(jwt)).map((engine) => ({
    key: engine.key,
    isEnabled: engine.key === "meilisearch",
    config: engine.config.map((cfg) => {
      const current = (JSON.parse(cfg.value) as { value?: unknown }).value;
      const value =
        engine.key === "meilisearch" && cfg.key in settings
          ? settings[cfg.key]
          : current;
      return { key: cfg.key, value: JSON.stringify({ v: value }) };
    }),
  }));
  const data = await gql<{
    search: { updateSearchEngines: { responseResult: GqlResult } };
  }>(
    `mutation ($engines: [SearchEngineInput]) {
      search { updateSearchEngines(engines: $engines) {
        responseResult { succeeded message }
      } }
    }`,
    { engines },
    jwt,
  );
  assertOk(data.search.updateSearchEngines.responseResult, "updateSearchEngines");
}

export type PageInput = {
  path: string;
  title: string;
  content: string;
  isPublished?: boolean;
  isPrivate?: boolean;
};

export async function createPage(jwt: string, page: PageInput): Promise<number> {
  const data = await gql<{
    pages: { create: { responseResult: GqlResult; page: { id: number } | null } };
  }>(
    `mutation ($path: String!, $title: String!, $content: String!, $pub: Boolean!, $priv: Boolean!) {
      pages { create(
        path: $path, title: $title, content: $content, description: "e2e",
        editor: "markdown", locale: "en", isPublished: $pub, isPrivate: $priv, tags: []
      ) { responseResult { succeeded message } page { id } } }
    }`,
    {
      path: page.path,
      title: page.title,
      content: page.content,
      pub: page.isPublished ?? true,
      priv: page.isPrivate ?? false,
    },
    jwt,
  );
  assertOk(data.pages.create.responseResult, `create ${page.path}`);
  return data.pages.create.page!.id;
}

/** Save a page with every field set, as the Wiki.js editor does: omitted
 * fields are not kept (an omitted isPublished unpublishes the page). */
export async function updatePage(jwt: string, id: number, page: PageInput): Promise<void> {
  const data = await gql<{ pages: { update: { responseResult: GqlResult } } }>(
    `mutation ($id: Int!, $path: String!, $title: String!, $content: String!, $pub: Boolean!, $priv: Boolean!) {
      pages { update(
        id: $id, path: $path, title: $title, content: $content, description: "e2e",
        editor: "markdown", locale: "en", isPublished: $pub, isPrivate: $priv, tags: []
      ) { responseResult { succeeded message } } }
    }`,
    {
      id,
      path: page.path,
      title: page.title,
      content: page.content,
      pub: page.isPublished ?? true,
      priv: page.isPrivate ?? false,
    },
    jwt,
  );
  assertOk(data.pages.update.responseResult, `update ${id}`);
}

export async function deletePage(jwt: string, id: number): Promise<void> {
  const data = await gql<{ pages: { delete: { responseResult: GqlResult } } }>(
    `mutation ($id: Int!) { pages { delete(id: $id) { responseResult { succeeded message } } } }`,
    { id },
    jwt,
  );
  assertOk(data.pages.delete.responseResult, `delete ${id}`);
}

export type WikiSearchResult = { id: string; title: string; path: string };

/** Search through Wiki.js, which routes the query to the active engine. */
export async function wikiSearch(jwt: string, q: string): Promise<WikiSearchResult[]> {
  const data = await gql<{ pages: { search: { results: WikiSearchResult[] } } }>(
    `query ($q: String!) { pages { search(query: $q) { results { id title path } } } }`,
    { q },
    jwt,
  );
  return data.pages.search.results;
}

/** Search Meilisearch directly, bypassing Wiki.js. */
export async function meiliSearch(q: string): Promise<{ id: number; title: string; path: string }[]> {
  const res = await fetch(`${MEILI_URL}/indexes/${INDEX_NAME}/search`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      authorization: `Bearer ${MEILI_KEY}`,
    },
    body: JSON.stringify({ q }),
  });
  if (res.status === 404) return [];
  if (!res.ok) throw new Error(`Meilisearch search ${res.status}: ${await res.text()}`);
  return ((await res.json()) as { hits: { id: number; title: string; path: string }[] }).hits;
}
