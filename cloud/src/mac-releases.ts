import { compareMacBuilds, isMacBuild, macFiles, macOrigin, macPrefix, macTip, readMacRelease, type MacRelease } from "../../apps/desktop/src/shared/mac-release";
import type { Env } from "./index";

function devBucket(env: Env) {
  return env.ANALYTICS_ENV === "dev" && env.HOST_RELEASES_URL === macOrigin ? env.DEV_HOST_RELEASES : undefined;
}

export async function macDownload(env: Env): Promise<Response> {
  const tip = await devBucket(env)?.get(macTip);
  if (!tip) return new Response(null, { status: 404 });
  const { version } = await readMacRelease(await tip.text());
  return new Response(null, { status: 302, headers: {
    Location: macOrigin + "/" + macPrefix(version) + "Codync-Dev.dmg",
    "Cache-Control": "no-store",
  } });
}

export async function trimDevMac(env: Env) {
  const bucket = devBucket(env);
  const tip = await bucket?.get(macTip);
  if (!bucket || !tip) return;
  await trimMacHistory(bucket, tip.etag, await readMacRelease(await tip.text()));
}

/** Never collect an unpublished newer build. CI only advances the tip to fresh immutable paths. */
export async function trimMacHistory(bucket: R2Bucket, etag: string, release: MacRelease) {
  const keep = [release.version, ...release.previous];
  if (keep.length !== 3) return;
  if (keep.some((v, i) => i && compareMacBuilds(v, keep[i-1]) >= 0)) throw new Error("invalid Mac history");
  for (const v of keep) {
    for (const file of macFiles) {
      if (!(await bucket.head(macPrefix(v) + file))?.size) throw new Error("missing protected Mac asset");
    }
  }
  const remove: string[] = [];
  let cursor: string | undefined;
  do {
    const page: R2Objects = await bucket.list({ prefix: "macos/builds/", cursor });
    for (const { key, uploaded } of page.objects) {
      const [, , version, name] = key.split("/");
      if (!isMacBuild(version) || key !== macPrefix(version) + name || !macFiles.includes(name)) continue;
      if (compareMacBuilds(version, keep[2]) < 0 && uploaded.getTime() < Date.now() - 6 * 3600_000) remove.push(key);
    }
    if (page.truncated && (!page.cursor || page.cursor === cursor)) throw new Error("invalid Mac cursor");
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  for (let i = 0; i < remove.length; i += 500) {
    if ((await bucket.head(macTip))?.etag !== etag) throw new Error("Mac release changed");
    await bucket.delete(remove.slice(i, i + 500));
  }
  console.log("Dev Mac retention", { keep, removed: remove.length });
}
