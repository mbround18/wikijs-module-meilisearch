import { defineConfig } from "@playwright/test";
import { WIKI3_URL } from "./lib/wiki3";

// The Wiki.js 3.x run: the wikijs3-sync service against a real Wiki.js 3.
// Kept apart from the 2.x config because each needs its own stack and
// global setup. Run with `pnpm --filter e2e test:wiki3`.
export default defineConfig({
  testDir: "./tests-wiki3",
  globalSetup: "./global-setup.wiki3.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 20_000 },
  reporter: [["list"], ["html", { open: "never", outputFolder: "playwright-report-wiki3" }]],
  outputDir: "test-results-wiki3",
  use: { baseURL: WIKI3_URL, trace: "retain-on-failure" },
  projects: [{ name: "wiki3" }],
});
