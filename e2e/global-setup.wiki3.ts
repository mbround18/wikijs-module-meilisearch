// Prepares a fresh Wiki.js 3.x (started by `make e2e-wiki3`): turns its API
// on, issues an API key and a webhook for the sync service, then starts the
// service with that key and waits until its first full sync is done.
import {
  WEBHOOK_TOKEN,
  WIKI3_URL,
  api,
  compose,
  login,
  siteId,
  syncReady,
} from "./lib/wiki3";

const HOOK_NAME = "e2e-wikijs3-sync";

async function poll<T>(what: string, fn: () => Promise<T>, timeoutMs = 180_000): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  let lastError: unknown;
  while (Date.now() < deadline) {
    try {
      return await fn();
    } catch (err) {
      lastError = err;
      await new Promise((r) => setTimeout(r, 1_000));
    }
  }
  throw new Error(`Timed out waiting for ${what}: ${String(lastError)}`);
}

function expectOk(res: { status: number; json: unknown }, what: string): void {
  if (res.status >= 300 || (res.json as { ok?: boolean } | null)?.ok === false) {
    throw new Error(`${what}: HTTP ${res.status} ${JSON.stringify(res.json)}`);
  }
}

export default async function globalSetup(): Promise<void> {
  await poll("Wiki.js 3 to respond", async () => {
    const res = await fetch(WIKI3_URL);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
  });
  const site = await poll("Wiki.js 3 bootstrap", siteId);
  // ADMIN_EMAIL / ADMIN_PASS in the compose file create this account.
  const session = await login(site);

  // API keys are refused until the API is turned on.
  expectOk(await api(session, "PUT", "/system/api", { isEnabled: true }), "enable API");

  const groups = (await api<{ id: string; name: string }[]>(session, "GET", "/groups")).json;
  const admins = groups.find((g) => g.name === "Administrators");
  if (!admins) throw new Error("no Administrators group");
  const key = await api<{ key: string }>(session, "POST", "/api-keys", {
    name: `e2e-wikijs3-sync-${Date.now()}`,
    expiration: "7d",
    groups: [admins.id],
  });
  expectOk(key, "create API key");

  const hooks = (await api<{ name: string }[]>(session, "GET", "/hooks")).json;
  if (!hooks.some((h) => h.name === HOOK_NAME)) {
    expectOk(
      await api(session, "POST", "/hooks", {
        name: HOOK_NAME,
        events: ["page:create", "page:edit", "page:rename", "page:delete"],
        url: "http://wikijs3-sync:8080/webhook",
        includeMetadata: false,
        includeContent: false,
        acceptUntrusted: false,
        authHeader: `Bearer ${WEBHOOK_TOKEN}`,
      }),
      "create webhook",
    );
  }

  compose(["up", "-d", "--no-build", "wikijs3-sync", "proxy"], { E2E_WIKI3_API_KEY: key.json.key });
  await poll("wikijs3-sync first full sync", async () => {
    if (!(await syncReady())) throw new Error("not ready");
  });

  // Workers inherit environment set here.
  process.env.E2E_WIKI3_COOKIE = session.cookie;
  process.env.E2E_WIKI3_SITE = site;
  process.env.E2E_WIKI3_API_KEY = key.json.key;
}
