// Installs a command-line tool our scripts pin by version and checksum (maestro-install.mjs, swiftlint/run.mjs), the
// same one on every computer and in CI (docs/guides/dependency-updates/tools.md#command-line-tools-we-download).
import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs'
import { join } from 'node:path'
import { promisify } from 'node:util'

/** A version no run has used for this long goes when another one is installed. */
const UNUSED_DAYS = 30
const run = promisify(execFile)

/** Downloads `url` to `file`; throws when what arrived isn't `checksum`. */
async function download(url, file, checksum) {
  // GitHub answers 5xx now and then, so a failed try is followed by up to four more, a little later each time. Ten
  // minutes a try: Maestro's 350 MB on a line of 5 Mbit/s.
  await run('curl', ['-fsSL', '--retry', '4', '--retry-all-errors', '--max-time', '600', '-o', file, url])
    .catch((error) => { throw new Error(`Could not download ${url}: ${error.stderr.trim() || error.message}`) })
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  const got = hash.digest('hex')
  if (got !== checksum) throw new Error(`${url} has the checksum ${got}, not the pinned ${checksum}: nothing was installed.`)
}

/** Deletes the versions beside `current` that nobody has used for UNUSED_DAYS, and installs cut short that long ago. */
function dropUnused(cache, current) {
  for (const name of readdirSync(cache).filter((n) => /^(\d+\.\d+\.\d+|installing-.*)$/.test(n) && n !== current)) {
    const folder = join(cache, name)
    if (Date.now() - statSync(folder).mtimeMs > UNUSED_DAYS * 86_400_000) rmSync(folder, { recursive: true, force: true })
  }
}

/**
 * The path of `bin` in the zip at `url`, which is downloaded, held against `checksum` and unpacked first when it is
 * missing. Each version has a folder of its own in `cache`, so checkouts on different commits run different ones side by
 * side; one on the PATH is neither used nor changed. `size` is what the user is told to wait for.
 */
export async function pinnedTool({ name, size, cache, version, url, checksum, bin: inZip }) {
  const folder = join(cache, version)
  const bin = join(folder, inZip)
  if (!existsSync(bin)) {
    console.error(`Downloading ${name} ${version} (${size}) to ${folder}`)
    mkdirSync(cache, { recursive: true })
    // Unpacked beside its place and moved there whole: a run beside this one never sees half of it.
    const work = mkdtempSync(join(cache, 'installing-'))
    try {
      await download(url, join(work, 'tool.zip'), checksum)
      await run('unzip', ['-q', join(work, 'tool.zip'), '-d', join(work, version)])
      try {
        renameSync(join(work, version), folder)
      } catch (error) {
        // Another run installed it meanwhile.
        if (!existsSync(bin)) throw error
      }
    } finally {
      rmSync(work, { recursive: true, force: true })
    }
    dropUnused(cache, version)
  }
  // Its last use, which dropUnused goes by.
  utimesSync(folder, new Date(), new Date())
  return bin
}
