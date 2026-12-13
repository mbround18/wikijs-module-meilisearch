import { expect, test } from "@playwright/test";
import {
  compose,
  createPage,
  deletePage,
  indexedDoc,
  plantDoc,
  sessionFromEnv,
  syncReady,
} from "../lib/wiki3";

// The full sync at startup repairs drift that webhooks alone cannot: Wiki.js
// gives up on a delivery after its retries, and the index can be written to
// by other means.
test.describe("startup reconcile", () => {
  const s = sessionFromEnv();
  let pageId: string | undefined;

  test.afterAll(async () => {
    if (pageId) await deletePage(s, pageId).catch(() => {});
  });

  test("restarting the service re-indexes pages and drops stale documents", async () => {
    test.setTimeout(120_000);
    pageId = await createPage(s, {
      path: "e2e/reconcile/kept",
      title: "Kept page",
      content: "Reconcile keeps pangolinstratus.",
    });
    await expect.poll(() => indexedDoc(pageId!)).not.toBeNull();

    // A document with no page behind it, as a missed delete would leave.
    const stale = "00000000-0000-4000-8000-0000000000aa";
    await plantDoc({ id: stale, path: "e2e/reconcile/stale", title: "Stale", content: "" });
    expect(await indexedDoc(stale)).not.toBeNull();

    compose(["restart", "wikijs3-sync"]);
    await expect.poll(syncReady, { timeout: 60_000 }).toBe(true);

    await expect.poll(() => indexedDoc(stale)).toBeNull();
    expect(await indexedDoc(pageId)).not.toBeNull();
  });
});
