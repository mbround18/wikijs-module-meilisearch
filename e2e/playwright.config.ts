import { defineConfig, devices } from "@playwright/test";
import { WIKI_URL } from "./lib/wiki";

// Specs share one Wiki.js instance and its single search index, so they run
// serially. Each spec file covers one feature and can be run on its own:
//   pnpm --filter e2e test tests/indexing.spec.ts
export default defineConfig({
  testDir: "./tests",
  globalSetup: "./global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  use: {
    baseURL: WIKI_URL,
    trace: "retain-on-failure",
  },
  projects: [{ name: "wiki2", use: { ...devices["Desktop Chrome"] } }],
});
