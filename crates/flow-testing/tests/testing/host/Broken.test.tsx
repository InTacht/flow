import { expect, open, test } from "@intacht/flow/test";

test("a module without createHost fails open", async () => {
  await expect(() => open("./App.tsx")).rejects.toThrow("createHost");
});
