import { expect, it, vi } from "vitest";
import { macDownload, trimMacHistory } from "../src/mac-releases";
import { macFiles, macPrefix, macTip, type MacRelease } from "../../apps/desktop/src/shared/mac-release";
import { env } from "./helpers";

const bucket = env.DEV_HOST_RELEASES!;
const version = (n: number) => "2.67.0-dev.500." + n;
const release = { version: version(11), previous: [version(10), version(9)] } as MacRelease;

it("keeps three numeric attempts across pages, newer uploads, Host and unknown files", async () => {
  const tip = await bucket.put(macTip, "test-only");
  if (!tip) throw new Error("missing tip");
  const key = (n: number) => macPrefix(version(n)) + macFiles[0];
  for (const n of [8, 9, 10, 11, 12]) {
    for (const name of macFiles) await bucket.put(macPrefix(version(n)) + name, "file");
  }
  const other = [key(8) + ".other", "latest/download/install.sh", "download/v2.1.1/install.sh"];
  for (const k of other) await bucket.put(k, "unrelated");
  const list = bucket.list.bind(bucket);
  const pages = vi.spyOn(bucket, "list").mockImplementation(opts => list({ ...opts, limit: 3 }));
  const later = Date.now() + 86400_000;
  const clock = vi.spyOn(Date, "now").mockReturnValue(later);
  try {
    await expect(trimMacHistory(bucket, "changed", release)).rejects.toThrow("changed");
    expect(await bucket.head(key(8))).toBeTruthy();
    await trimMacHistory(bucket, tip.etag, release);
    expect(await bucket.head(key(8))).toBeNull();
    for (const k of [...other, key(9), key(10), key(11), key(12)]) expect(await bucket.head(k)).toBeTruthy();
    expect(pages.mock.calls.length).toBeGreaterThan(2);
    await bucket.delete(key(9));
    await expect(trimMacHistory(bucket, tip.etag, release)).rejects.toThrow("missing protected");
    expect((await macDownload({ ...env, ANALYTICS_ENV: "main" })).status).toBe(404);
    await expect(macDownload(env)).rejects.toThrow();
  } finally {
    pages.mockRestore();
    clock.mockRestore();
    await bucket.delete(macTip);
  }
})
