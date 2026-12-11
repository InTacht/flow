// The Rust root tested from TypeScript: `flow test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`flow.json` "root").
import { expect, open, test } from "@intacht/flow/test";

test("counts taps", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("Count: 0");
  await app.press("Tap");
  await app.press("Tap");
  expect(app.texts()).toContain("Count: 2");
});
