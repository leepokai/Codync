import { createScheduledController } from "cloudflare:test";
import { beforeEach, expect, it, vi } from "vitest";
import worker from "../src/index";
import { env } from "./helpers";

const bucket = env.DEV_HOST_RELEASES!;
const run = (bindings = env) => worker.scheduled(createScheduledController({ cron: "15 20 * * *" }), bindings);
const platforms = ["linux-arm64", "linux-x86_64", "macos-arm64", "macos-x86_64"];

async function publish(version: string, latest = false) {
  const prefix = latest ? "latest/download/" : `download/v${version}/`;
  await bucket.put(prefix + "codync-host-compat.json", JSON.stringify({ version, minApp: "1.2.3" }));
  await bucket.put(prefix + "install.sh", "installer");
  for (const platform of platforms) {
    const stem = "codync-host-" + platform;
    const url = `https://dev-releases.codync.dev/download/v${version}/${stem}.tar.gz`;
    await bucket.put(prefix + stem + ".update.json", JSON.stringify({ version, url }));
    for (const ext of [".update.json.sig", ".tar.gz", ".tar.gz.sha256"]) await bucket.put(prefix + stem + ext, "data");
  }
}

beforeEach(async () => {
  for (const prefix of ["download/", "latest/", "host-sweeps/"]) {
    const keys = (await bucket.list({ prefix })).objects.map(obj => obj.key);
    if (keys.length) await bucket.delete(keys);
  }
});

it("keeps the three most recently published distinct hosts across pages, plus latest, partial uploads and unrelated files", async () => {
  for (const v of ["2.3.0", "2.1.0", "2.2.0", "2.4.0", "2.5.0", "2.6.0", "2.1.0"]) await publish(v);
  await publish("2.3.0", true);
  await bucket.put("download/v2.6.0/.host-publishing", "");
  await bucket.put("download/v2.2.0/Codync.dmg", "desktop");
  await bucket.put("download/v2.7.0/install.sh", "partial");
  const list = bucket.list.bind(bucket);
  const pages = vi.spyOn(bucket, "list").mockImplementation(opts => list({ ...opts, limit: 13 }));
  try {
    await run();
    expect(pages.mock.calls.length).toBeGreaterThan(1);
  } finally {
    pages.mockRestore();
  }
  const keys = async (prefix: string) => (await bucket.list({ prefix })).objects.map(obj => obj.key);
  expect(await keys("download/v2.2.0/")).toEqual(["download/v2.2.0/Codync.dmg"]);
  for (const v of ["2.1.0", "2.3.0", "2.4.0", "2.5.0"]) expect(await keys(`download/v${v}/`)).toHaveLength(18);
  expect(await keys("download/v2.6.0/")).toHaveLength(19);
  expect(await keys("download/v2.7.0/")).toHaveLength(1);
  expect(await keys("latest/")).toHaveLength(18);
  expect(await keys("host-sweeps/")).toEqual([]);
});

it("refuses production and missing bindings", async () => {
  await expect(run({ ...env, ANALYTICS_ENV: "main" })).rejects.toThrow("dev channel");
  await expect(run({ ...env, DEV_HOST_RELEASES: undefined })).rejects.toThrow("dev channel");
});

it("never deletes when a latest manifest points elsewhere and releases the lease on error", async () => {
  for (const v of ["2.1.0", "2.2.0", "2.3.0", "2.4.0"]) await publish(v);
  await publish("2.4.0", true);
  await bucket.put("latest/download/codync-host-linux-arm64.update.json", "{}");
  await expect(run()).rejects.toThrow("inconsistent");
  expect((await bucket.list({ prefix: "download/" })).objects).toHaveLength(72);
  expect((await bucket.list({ prefix: "host-sweeps/" })).objects).toHaveLength(0);
});

it("rebuilds the update catalog even after a manual trim, preserving each retained minimum app", async () => {
  await env.DB.prepare("INSERT OR REPLACE INTO host_releases VALUES ('2.0.0', '1.0.0')").run();
  for (const v of ["2.1.0", "2.2.0", "2.3.0"]) await publish(v);
  await publish("2.3.0", true);
  await bucket.put("download/v2.2.0/codync-host-compat.json", JSON.stringify({ version: "2.2.0", minApp: "1.9.0" }));
  await run();
  const rows = await env.DB.prepare("SELECT version, min_app FROM host_releases ORDER BY version").raw();
  expect(rows).toEqual([["2.1.0", "1.2.3"], ["2.2.0", "1.9.0"], ["2.3.0", "1.2.3"]]);
});

it("expires a failed upload after a day and three newer successes without deleting its retry marker", async () => {
  await bucket.put("download/v2.0.0/.host-publishing", "");
  await bucket.put("download/v2.0.0/install.sh", "partial");
  for (const v of ["2.1.0", "2.2.0", "2.3.0"]) await publish(v);
  await publish("2.3.0", true);
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 2 * 86_400_000);
  try {
    await run();
    expect(await bucket.head("download/v2.0.0/install.sh")).toBeNull();
    expect(await bucket.head("download/v2.0.0/.host-publishing")).not.toBeNull();
  } finally {
    clock.mockRestore();
  }
});
