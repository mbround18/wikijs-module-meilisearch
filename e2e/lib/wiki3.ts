// Helpers for the Wiki.js 3.x run: its REST API (`/_api`) with a signed-in
// session, Meilisearch read directly, and the wikijs3-sync container.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

export const WIKI3_URL = process.env.E2E_WIKI3_URL ?? "http://localhost:3200";
export const MEILI3_URL = process.env.E2E_MEILI3_URL ?? "http://localhost:7900";
export const SYNC_URL = process.env.E2E_SYNC_URL ?? "http://localhost:8090";
/** Wiki.js behind the ingress that routes its search box to wikijs3-sync. */
export const PROXY3_URL = process.env.E2E_PROXY3_URL ?? "http://localhost:3300";
export const MEILI_KEY = "e2e-master-key";
export const INDEX_NAME = "wiki_index";
export const WEBHOOK_TOKEN = "e2e-webhook-token";
export const ADMIN = { email: "admin@example.com", password: "e2e-admin-password" };

const COMPOSE_FILE = fileURLToPath(new URL("../docker-compose.wiki3.yml", import.meta.url));

/** Run `docker compose` against the 3.x stack. */
export function compose(args: string[], env: Record<string, string> = {}): void {
  execFileSync("docker", ["compose", "-f", COMPOSE_FILE, "--profile", "sync", ...args], {
    env: { ...process.env, ...env },
    stdio: "inherit",
  });
}

export type Session = { cookie: string; siteId: string };

export async function api<T>(
  session: Pick<Session, "cookie"> | null,
  method: string,
  path: string,
  body?: unknown,
): Promise<{ status: number; json: T }> {
  const res = await fetch(`${WIKI3_URL}/_api${path}`, {
    method,
    headers: {
      // Wiki.js 3 refuses cross-site mutations; say we are the site itself.
      origin: WIKI3_URL,
      ...(body === undefined ? {} : { "content-type": "application/json" }),
      ...(session ? { cookie: session.cookie } : {}),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  return { status: res.status, json: (text ? JSON.parse(text) : null) as T };
}

async function ok<T>(p: Promise<{ status: number; json: T }>, what: string): Promise<T> {
  const { status, json } = await p;
  if (status >= 300 || (json as { ok?: boolean } | null)?.ok === false) {
    throw new Error(`${what}: HTTP ${status} ${JSON.stringify(json)}`);
  }
  return json;
}

export async function siteId(): Promise<string> {
  const boot = await ok(api<{ site: { id: string } }>(null, "GET", "/bootstrap"), "bootstrap");
  return boot.site.id;
}

/** Sign in as the admin; Wiki.js 3 keeps the session in a cookie. */
export async function login(site: string): Promise<Session> {
  const strategies = await ok(
    api<{ id: string; activeStrategy: { strategy: { key: string } } }[]>(
      null,
      "GET",
      `/sites/${site}/auth/strategies`,
    ),
    "strategies",
  );
  const local = strategies.find((s) => s.activeStrategy.strategy.key === "local");
  if (!local) throw new Error("no local auth strategy");
  const res = await fetch(`${WIKI3_URL}/_api/sites/${site}/auth/login`, {
    method: "PUT",
    headers: { origin: WIKI3_URL, "content-type": "application/json" },
    body: JSON.stringify({
      strategyId: local.id,
      username: ADMIN.email,
      password: ADMIN.password,
    }),
  });
  const body = (await res.json()) as { ok: boolean; authenticated?: boolean };
  if (!body.ok || !body.authenticated) throw new Error(`login: ${JSON.stringify(body)}`);
  const cookie = res.headers
    .getSetCookie()
    .map((c) => c.split(";")[0])
    .join("; ");
  return { cookie, siteId: site };
}

export function sessionFromEnv(): Session {
  const cookie = process.env.E2E_WIKI3_COOKIE;
  const site = process.env.E2E_WIKI3_SITE;
  if (!cookie || !site) throw new Error("wiki3 global setup did not run");
  return { cookie, siteId: site };
}

export type NewPage = {
  path: string;
  title: string;
  content: string;
  publishState?: "draft" | "published";
};

export async function createPage(s: Session, page: NewPage): Promise<string> {
  const res = await ok(
    api<{ page: { id: string } }>(s, "POST", `/sites/${s.siteId}/pages`, {
      editor: "markdown",
      locale: "en",
      publishState: "published",
      ...page,
    }),
    `create ${page.path}`,
  );
  return res.page.id;
}

export async function updatePage(s: Session, id: string, fields: Record<string, unknown>) {
  await ok(api(s, "PATCH", `/sites/${s.siteId}/pages/${id}`, fields), `update ${id}`);
}

export async function movePage(s: Session, id: string, path: string) {
  await ok(api(s, "PUT", `/sites/${s.siteId}/pages/${id}/path`, { path }), `move ${id}`);
}

export async function deletePage(s: Session, id: string) {
  await ok(api(s, "DELETE", `/sites/${s.siteId}/pages/${id}`), `delete ${id}`);
}

export type IndexedDoc = { id: string; path: string; title: string; content: string };

async function meili(path: string, init: RequestInit = {}): Promise<Response> {
  return fetch(`${MEILI3_URL}${path}`, {
    ...init,
    headers: {
      authorization: `Bearer ${MEILI_KEY}`,
      "content-type": "application/json",
      ...init.headers,
    },
  });
}

/** The indexed document for a page id, or null when it is not indexed. */
export async function indexedDoc(id: string): Promise<IndexedDoc | null> {
  const res = await meili(`/indexes/${INDEX_NAME}/documents/${id}`);
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`Meilisearch ${res.status}: ${await res.text()}`);
  return (await res.json()) as IndexedDoc;
}

/** Write a document straight into the index, bypassing the sync service. */
export async function plantDoc(doc: IndexedDoc): Promise<void> {
  const res = await meili(`/indexes/${INDEX_NAME}/documents`, {
    method: "POST",
    body: JSON.stringify([doc]),
  });
  const { taskUid } = (await res.json()) as { taskUid: number };
  for (;;) {
    const task = (await (await meili(`/tasks/${taskUid}`)).json()) as { status: string };
    if (task.status === "succeeded") return;
    if (task.status === "failed" || task.status === "canceled") throw new Error(`task ${taskUid} ${task.status}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

export async function syncReady(): Promise<boolean> {
  try {
    return (await fetch(`${SYNC_URL}/readyz`)).ok;
  } catch {
    return false;
  }
}

export type GroupRule = {
  id: string;
  name: string;
  roles: string[];
  match: string;
  mode: string;
  path: string;
  locales?: string[];
};

/** Replace a group's page rules; returns the rules it had before. */
export async function setGroupRules(s: Session, groupName: string, rules: (old: GroupRule[]) => GroupRule[]) {
  const groups = await ok(api<{ id: string; name: string }[]>(s, "GET", "/groups"), "groups");
  const group = groups.find((g) => g.name === groupName);
  if (!group) throw new Error(`no ${groupName} group`);
  const full = await ok(api<{ rules: GroupRule[] }>(s, "GET", `/groups/${group.id}`), `group ${groupName}`);
  await ok(api(s, "PUT", `/groups/${group.id}`, { rules: rules(full.rules) }), `update ${groupName}`);
  return full.rules;
}

export type SearchHit = { id: string; path: string; title: string };

/** A search-box request through the ingress, as a guest or with a session. */
export async function searchBox(
  route: "search" | "suggest",
  site: string,
  params: Record<string, string>,
  cookie?: string,
): Promise<{ status: number; engine: string | null; results: SearchHit[]; totalHits?: number }> {
  const qs = new URLSearchParams(params).toString();
  const res = await fetch(`${PROXY3_URL}/_api/sites/${site}/pages/${route}?${qs}`, {
    headers: cookie ? { cookie } : {},
  });
  const body = (await res.json()) as { results?: SearchHit[]; totalHits?: number };
  return {
    status: res.status,
    engine: res.headers.get("x-search-engine"),
    results: body.results ?? [],
    totalHits: body.totalHits,
  };
}
