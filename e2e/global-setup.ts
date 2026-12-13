// Brings a fresh Wiki.js 2.x (started by `make e2e`) through its setup
// wizard, then makes Meilisearch the active search engine.
import { ADMIN, WIKI_URL, enableMeilisearch, login } from "./lib/wiki";

async function poll<T>(what: string, fn: () => Promise<T>, timeoutMs = 120_000): Promise<T> {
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

export default async function globalSetup(): Promise<void> {
  await poll("Wiki.js to respond", async () => {
    const res = await fetch(WIKI_URL);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
  });

  // On a fresh install every route serves the setup wizard and /finalize
  // completes it. Once installed, /finalize is a 404 and login just works.
  const jwt = await login().catch(async () => {
    const res = await fetch(`${WIKI_URL}/finalize`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        adminEmail: ADMIN.email,
        adminPassword: ADMIN.password,
        adminPasswordConfirm: ADMIN.password,
        siteUrl: WIKI_URL,
        telemetry: false,
      }),
    });
    const body = (await res.json()) as { ok: boolean; error?: string };
    if (!body.ok) throw new Error(`Wiki.js setup failed: ${body.error}`);
    // Wiki.js restarts itself after setup; wait until login succeeds.
    return poll("Wiki.js to finish setup", login);
  });

  await enableMeilisearch(jwt);
  // Workers inherit environment set here.
  process.env.E2E_ADMIN_JWT = jwt;
}
