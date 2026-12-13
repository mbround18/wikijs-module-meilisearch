import { expect, test } from "@playwright/test";
import { INDEX_NAME, MEILI_KEY, MEILI_URL, adminToken, searchEngines } from "../lib/wiki";

test.describe("engine registration", () => {
  test("Wiki.js lists the Meilisearch module as the active engine", async () => {
    const engines = await searchEngines(adminToken());
    const meili = engines.find((e) => e.key === "meilisearch");
    expect(meili, "module not discovered from /wiki/server/modules/search").toBeTruthy();
    expect(meili!.isEnabled).toBe(true);
    expect(engines.filter((e) => e.isEnabled).map((e) => e.key)).toEqual(["meilisearch"]);
  });

  test("activation creates the index with id as primary key", async () => {
    await expect
      .poll(async () => {
        const res = await fetch(`${MEILI_URL}/indexes/${INDEX_NAME}`, {
          headers: { authorization: `Bearer ${MEILI_KEY}` },
        });
        return res.ok ? ((await res.json()) as { primaryKey: string }).primaryKey : res.status;
      })
      .toBe("id");
  });
});
