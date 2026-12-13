import { randomUUID } from "node:crypto";
import { expect, test } from "@playwright/test";
import {
  PROXY3_URL,
  type GroupRule,
  api,
  createPage,
  deletePage,
  indexedDoc,
  searchBox,
  sessionFromEnv,
  setGroupRules,
} from "../lib/wiki3";

// A made-up word, so only these pages match, and a misspelling of it that
// Wiki.js's own Postgres search would not match but Meilisearch does.
const WORD = "quokkaberry";
const TYPO = "quokkabery";
const PUBLIC = { path: "e2e/search/public", title: "Quokkaberry public guide" };
const PRIVATE = { path: "e2e-private/quokkaberry", title: "Quokkaberry private notes" };

test.describe("Wiki.js 3's search box is answered from Meilisearch", () => {
  test.describe.configure({ mode: "serial" });

  const s = sessionFromEnv();
  const ids: { public?: string; private?: string } = {};
  let guestRules: GroupRule[] | undefined;

  test.beforeAll(async () => {
    // A fresh Wiki.js 3 is private: the Guests "Default Rule" denies
    // reading everything. Open it up as an operator would, except for
    // e2e-private/, which guests still may not read.
    guestRules = await setGroupRules(s, "Guests", (old) => [
      ...old.map((r) => (r.path === "" && r.mode === "DENY" ? { ...r, mode: "ALLOW" } : r)),
      {
        id: randomUUID(),
        name: "e2e: hide e2e-private from guests",
        roles: ["read:pages"],
        match: "START",
        mode: "DENY",
        path: "e2e-private",
        locales: [],
      },
    ]);
    ids.public = await createPage(s, { ...PUBLIC, content: `How to grow a ${WORD} bush.` });
    ids.private = await createPage(s, { ...PRIVATE, content: `Where the ${WORD} is buried.` });
    for (const id of [ids.public, ids.private]) {
      await expect.poll(() => indexedDoc(id), { timeout: 15_000 }).not.toBeNull();
    }
  });

  test.afterAll(async () => {
    if (guestRules) await setGroupRules(s, "Guests", () => guestRules!).catch(() => {});
    for (const id of [ids.public, ids.private]) {
      if (id) await deletePage(s, id).catch(() => {});
    }
  });

  test("Wiki.js shows guests the public page and hides the private one", async () => {
    const publicAsGuest = await api(null, "GET", `/sites/${s.siteId}/pages/${ids.public}`);
    expect(publicAsGuest.status).toBe(200);
    const asGuest = await api(null, "GET", `/sites/${s.siteId}/pages/${ids.private}`);
    expect(asGuest.status).toBe(404);
    const asAdmin = await api(s, "GET", `/sites/${s.siteId}/pages/${ids.private}`);
    expect(asAdmin.status).toBe(200);
  });

  test("an admin's search, misspelled, finds both pages", async () => {
    const r = await searchBox("search", s.siteId, { query: TYPO }, s.cookie);
    expect(r.status).toBe(200);
    expect(r.engine).toBe("meilisearch");
    expect(r.results.map((h) => h.id).sort()).toEqual([ids.public, ids.private].sort());
    expect(r.totalHits).toBe(2);
  });

  test("a guest's search only returns what Wiki.js lets them read", async () => {
    const r = await searchBox("search", s.siteId, { query: TYPO });
    expect(r.engine).toBe("meilisearch");
    expect(r.results.map((h) => h.id)).toEqual([ids.public]);
    expect(r.totalHits).toBe(1);
  });

  test("suggestions are filtered the same way", async () => {
    const asGuest = await searchBox("suggest", s.siteId, { query: WORD, locale: "en" });
    expect(asGuest.engine).toBe("meilisearch");
    expect(asGuest.results.map((h) => h.title)).toEqual([PUBLIC.title]);
    const asAdmin = await searchBox("suggest", s.siteId, { query: WORD, locale: "en" }, s.cookie);
    expect(asAdmin.results.map((h) => h.title).sort()).toEqual([PRIVATE.title, PUBLIC.title].sort());
  });

  test("filters the index cannot apply are left to Wiki.js", async () => {
    const byPath = await searchBox("search", s.siteId, { query: WORD, path: "e2e/search" }, s.cookie);
    expect(byPath.status).toBe(200);
    expect(byPath.engine).toBe("wikijs");
    expect(byPath.results.map((h) => h.id)).toEqual([ids.public]);
    const invalid = await searchBox("search", s.siteId, { query: WORD, limit: "500" });
    expect(invalid.engine).toBe("wikijs");
    expect(invalid.status).toBe(400);
  });

  test("the header search box suggests and searches through Meilisearch", async ({ page }) => {
    const fromMeili = (route: string) =>
      page.waitForResponse(
        (r) => r.url().includes(`/pages/${route}?`) && r.headers()["x-search-engine"] === "meilisearch",
      );

    await page.goto(`${PROXY3_URL}/${PUBLIC.path}`);
    const box = page.getByLabel("Search...").first();
    await expect(box).toBeVisible();

    const suggested = fromMeili("suggest");
    await box.fill(TYPO);
    await suggested;
    await expect(page.getByText(PUBLIC.title).first()).toBeVisible();
    await expect(page.getByText(PRIVATE.title)).toHaveCount(0);

    const searched = fromMeili("search");
    await box.press("Enter");
    await page.waitForURL(/\/_search/);
    await searched;
    await expect(page.getByText(PUBLIC.title).first()).toBeVisible();
    await expect(page.getByText(PRIVATE.title)).toHaveCount(0);
  });
});
