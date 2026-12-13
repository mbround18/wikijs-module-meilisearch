import { expect, test } from "@playwright/test";
import {
  adminToken,
  createPage,
  deletePage,
  meiliSearch,
  updatePage,
  wikiSearch,
} from "../lib/wiki";

// Distinctive words so a match can only come from the page under test.
const FIRST = "quokkazephyr";
const SECOND = "marmotnimbus";
const LIFECYCLE = { path: "e2e/indexing/lifecycle", title: "Lifecycle page" };

const indexedIds = async (q: string) => (await meiliSearch(q)).map((h) => h.id);

test.describe("page lifecycle is mirrored into Meilisearch", () => {
  // Each step builds on the page the previous one left behind.
  test.describe.configure({ mode: "serial" });

  const jwt = adminToken();
  let lifecycleId: number | undefined;
  const leftovers: number[] = [];

  test.afterAll(async () => {
    for (const id of [lifecycleId, ...leftovers]) {
      if (id !== undefined) await deletePage(jwt, id).catch(() => {});
    }
  });

  test("a published page is indexed and found through Wiki.js search", async () => {
    lifecycleId = await createPage(jwt, {
      ...LIFECYCLE,
      content: `# Lifecycle\n\nThis page mentions ${FIRST}.`,
    });

    await expect.poll(() => indexedIds(FIRST)).toContain(lifecycleId);
    await expect
      .poll(async () => (await wikiSearch(jwt, FIRST)).map((r) => r.path))
      .toContain(LIFECYCLE.path);
  });

  test("an update replaces the indexed content", async () => {
    await updatePage(jwt, lifecycleId!, {
      ...LIFECYCLE,
      content: `# Lifecycle\n\nNow it mentions ${SECOND}.`,
    });

    await expect.poll(() => indexedIds(SECOND)).toContain(lifecycleId);
    await expect.poll(() => indexedIds(FIRST)).not.toContain(lifecycleId);
  });

  test("a deleted page is removed from the index", async () => {
    const id = lifecycleId!;
    await deletePage(jwt, id);
    lifecycleId = undefined;

    await expect.poll(() => indexedIds(SECOND)).not.toContain(id);
  });

  test("an unpublished page is not indexed", async () => {
    const draft = await createPage(jwt, {
      path: "e2e/indexing/draft",
      title: "Draft page",
      content: "Draft mentions wombatcirrus.",
      isPublished: false,
    });
    leftovers.push(draft);

    // Index a published control page afterwards: once it is searchable, the
    // draft has had the same chance to be indexed.
    const control = await createPage(jwt, {
      path: "e2e/indexing/control",
      title: "Control page",
      content: "Control mentions wombatcirrus.",
    });
    leftovers.push(control);

    await expect.poll(() => indexedIds("wombatcirrus")).toContain(control);
    expect(await indexedIds("wombatcirrus")).not.toContain(draft);
  });
});
