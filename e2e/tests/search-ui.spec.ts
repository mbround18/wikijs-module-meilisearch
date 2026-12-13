import { expect, test } from "@playwright/test";
import { adminToken, createPage, deletePage, meiliSearch } from "../lib/wiki";

const WORD = "pangolinstratus";
const TITLE = "Searchable from the header";

test.describe("search from the Wiki.js UI", () => {
  const jwt = adminToken();
  let id: number;
  let startId: number;

  test.beforeAll(async () => {
    startId = await createPage(jwt, {
      path: "e2e/search-ui/start",
      title: "Start here",
      content: "# Start\n\nNothing to find here.",
    });
    id = await createPage(jwt, {
      path: "e2e/search-ui/target",
      title: TITLE,
      content: `# Target\n\nFind me by ${WORD}.`,
    });
    await expect.poll(async () => (await meiliSearch(WORD)).map((h) => h.id)).toContain(id);
  });

  test.afterAll(async () => {
    for (const pageId of [id, startId]) await deletePage(jwt, pageId).catch(() => {});
  });

  test("typing in the header search shows the page and opens it", async ({ page }) => {
    // A fresh wiki's "/" is the create-home-page screen, which has no header,
    // so start from another page.
    await page.goto("/e2e/search-ui/start");
    await page.getByLabel("Search...").fill(WORD);

    const result = page.locator(".search-results").getByText(TITLE);
    await expect(result).toBeVisible();
    await result.click();
    await expect(page).toHaveURL(/\/e2e\/search-ui\/target$/);
  });
});
