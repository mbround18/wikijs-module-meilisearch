import { expect, test } from "@playwright/test";
import {
  INDEX_NAME,
  MEILI3_URL,
  MEILI_KEY,
  createPage,
  deletePage,
  indexedDoc,
  movePage,
  sessionFromEnv,
  updatePage,
} from "../lib/wiki3";

const docOf = (id: string) => () => indexedDoc(id);

test.describe("wikijs3-sync mirrors page webhooks into Meilisearch", () => {
  // Each step builds on the page the previous one left behind.
  test.describe.configure({ mode: "serial" });

  const s = sessionFromEnv();
  let id: string | undefined;
  const leftovers: string[] = [];

  test.afterAll(async () => {
    for (const pageId of [id, ...leftovers]) {
      if (pageId) await deletePage(s, pageId).catch(() => {});
    }
  });

  test("the index exists with id as primary key", async () => {
    const res = await fetch(`${MEILI3_URL}/indexes/${INDEX_NAME}`, {
      headers: { authorization: `Bearer ${MEILI_KEY}` },
    });
    expect(((await res.json()) as { primaryKey: string }).primaryKey).toBe("id");
  });

  test("a published page is indexed with its content", async () => {
    id = await createPage(s, {
      path: "e2e/sync/lifecycle",
      title: "Lifecycle page",
      content: "# Lifecycle\n\nThis page mentions quokkazephyr.",
    });
    await expect.poll(docOf(id)).toMatchObject({
      id,
      path: "e2e/sync/lifecycle",
      title: "Lifecycle page",
      content: expect.stringContaining("quokkazephyr"),
    });
  });

  test("an edit re-indexes the new content", async () => {
    await updatePage(s, id!, { content: "# Lifecycle\n\nNow it mentions marmotnimbus." });
    await expect.poll(async () => (await indexedDoc(id!))?.content).toContain("marmotnimbus");
  });

  test("a move re-indexes the new path", async () => {
    await movePage(s, id!, "e2e/sync/moved");
    await expect.poll(async () => (await indexedDoc(id!))?.path).toBe("e2e/sync/moved");
  });

  test("unpublishing removes the page from the index", async () => {
    await updatePage(s, id!, { publishState: "draft" });
    await expect.poll(docOf(id!)).toBeNull();
  });

  test("republishing and then deleting removes it again", async () => {
    await updatePage(s, id!, { publishState: "published" });
    await expect.poll(docOf(id!)).not.toBeNull();
    await deletePage(s, id!);
    const deleted = id!;
    id = undefined;
    await expect.poll(docOf(deleted)).toBeNull();
  });

  test("a draft is never indexed", async () => {
    const draft = await createPage(s, {
      path: "e2e/sync/draft",
      title: "Draft page",
      content: "Draft mentions wombatcirrus.",
      publishState: "draft",
    });
    leftovers.push(draft);
    // A published control page created afterwards: once it is indexed, the
    // draft's webhook has been handled too.
    const control = await createPage(s, {
      path: "e2e/sync/control",
      title: "Control page",
      content: "Control mentions wombatcirrus.",
    });
    leftovers.push(control);

    await expect.poll(docOf(control)).not.toBeNull();
    expect(await indexedDoc(draft)).toBeNull();
  });
});
