import { expect, open, test } from "@intacht/flow/test";

test("saves the name", async () => {
  const app = await open("./App.tsx");
  expect(app.texts()).toContain("Nothing saved");
  await app.type("id:name", "Ada");
  await app.press("Save");
  expect(app.texts()).toContain("Saved Ada");
});
