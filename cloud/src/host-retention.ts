import type { Env } from "./index";

const channel = "https://dev-releases.codync.dev";
const platforms = ["linux-arm64", "linux-x86_64", "macos-arm64", "macos-x86_64"];
const files = new Set([
  "install.sh", "codync-host-compat.json",
  ...platforms.flatMap(platform => [".tar.gz", ".tar.gz.sha256", ".update.json", ".update.json.sig"]
    .map(extension => `codync-host-${platform}${extension}`)),
]);

/** A mixed or malformed latest can be a publication in progress. Leave every version alone. */
async function latestVersion(bucket: R2Bucket): Promise<string> {
  const latest = "latest/download/";
  const compat = await (await bucket.get(latest + "codync-host-compat.json"))?.json<{ version: string }>();
  if (!compat || !/^\d+\.\d+\.\d+$/.test(compat.version)) throw new Error("invalid dev host version");
  for (const platform of platforms) {
    const stem = "codync-host-" + platform;
    const manifest = await (await bucket.get(latest + stem + ".update.json"))?.json<{ version: string; url: string }>();
    if (manifest?.version !== compat.version || manifest.url !== `${channel}/download/v${compat.version}/${stem}.tar.gz`) {
      throw new Error("inconsistent dev host manifests");
    }
  }
  return compat.version;
}

async function history(bucket: R2Bucket) {
  const versions = new Map<string, { count: number; published: number }>();
  const publishing = new Set<string>();
  let cursor: string | undefined;
  do {
    const page: R2Objects = await bucket.list({ prefix: "download/v", cursor });
    for (const object of page.objects) {
      const match = /^download\/v(\d+\.\d+\.\d+)\/([^/]+)$/.exec(object.key);
      if (!match) continue;
      const [, version, name] = match;
      if (name === ".host-publishing") publishing.add(version);
      if (!files.has(name) || !object.size) continue;
      const entry = versions.get(version) ?? { count: 0, published: 0 };
      entry.count++;
      entry.published = Math.max(entry.published, object.uploaded.getTime());
      versions.set(version, entry);
    }
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  return [...versions].filter(([version, entry]) => entry.count === files.size && !publishing.has(version))
    .sort((a, b) => b[1].published - a[1].published);
}

/** host.yml announces a publication before checking these leases. Each invocation owns only its own lease. */
export async function trimDevHosts(env: Env): Promise<void> {
  const bucket = env.DEV_HOST_RELEASES;
  if (!bucket || env.HOST_RELEASES_URL !== channel || env.ANALYTICS_ENV !== "dev") {
    throw new Error("dev host retention requires the dev channel");
  }
  const lease = "host-sweeps/" + crypto.randomUUID();
  await bucket.put(lease, "active");
  try {
    const releases = await history(bucket);
    if (releases.length <= 3) return;
    const latest = await latestVersion(bucket);
    if (!releases.some(([version]) => version === latest)) throw new Error("incomplete latest dev host");
    const threshold = releases[2][1].published;
    for (const [version, { published }] of releases.slice(3)) {
      if (version === latest || published === threshold) continue;
      const prefix = `download/v${version}/`;
      if (await bucket.head(prefix + ".host-publishing")) continue;
      await bucket.delete([...files].map(file => prefix + file));
      console.log("Removed old dev host", version);
    }
  } finally {
    await bucket.delete(lease);
  }
}
