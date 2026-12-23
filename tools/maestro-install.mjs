#!/usr/bin/env node
// The Maestro our flows are written against: tools/maestro.json names its version and its release archive's checksum,
// for this computer and for CI alike (docs/guides/dependency-updates/tools.md#command-line-tools-we-download).
//
//   node tools/maestro-install.mjs   prints the path of its `maestro`, downloaded from GitHub first when it isn't here
//
// Each version has a folder of its own in ~/.cache/codync-maestro, so checkouts on different commits run different ones
// side by side; the `maestro` on the PATH (~/.maestro) is neither used nor changed.
import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

const { version, sha256 } = JSON.parse(readFileSync(join(import.meta.dirname, 'maestro.json'), 'utf8'))
const RELEASE = `https://github.com/mobile-dev-inc/Maestro/releases/download/cli-${version}/maestro.zip`
/** Where this computer keeps its Maestro versions, and the runs' queue (maestro-queue.mjs). */
export const maestroCache = () => join(homedir(), '.cache/codync-maestro')
/** A version no run has used for this long goes when another one is installed. */
const UNUSED_DAYS = 30
const run = promisify(execFile)

/** Downloads `url` to `file`; throws when what arrived isn't `checksum`. */
async function download(url, file, checksum) {
  // GitHub answers 5xx now and then, so a failed try is followed by up to four more, a little later each time. Ten
  // minutes a try: 350 MB on a line of 5 Mbit/s.
  await run('curl', ['-fsSL', '--retry', '4', '--retry-all-errors', '--max-time', '600', '-o', file, url])
    .catch((error) => { throw new Error(`Could not download ${url}: ${error.stderr.trim() || error.message}`) })
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  const got = hash.digest('hex')
  if (got !== checksum) throw new Error(`${url} has the checksum ${got}, not the pinned ${checksum}: nothing was installed.`)
}

/** Deletes the versions beside `current` that nobody has used for UNUSED_DAYS, and installs cut short that long ago. */
function dropUnused(current) {
  for (const name of readdirSync(maestroCache()).filter((n) => /^(\d+\.\d+\.\d+|installing-.*)$/.test(n) && n !== current)) {
    const folder = join(maestroCache(), name)
    if (Date.now() - statSync(folder).mtimeMs > UNUSED_DAYS * 86_400_000) rmSync(folder, { recursive: true, force: true })
  }
}

/** The path of the pinned version's `maestro`, installed first when it is missing. */
export async function maestroBin({ url = RELEASE, checksum = sha256 } = {}) {
  const folder = join(maestroCache(), version)
  const bin = join(folder, 'maestro/bin/maestro')
  if (!existsSync(bin)) {
    console.error(`Downloading Maestro ${version} (350 MB) to ${folder}`)
    mkdirSync(maestroCache(), { recursive: true })
    // Unpacked beside its place and moved there whole: a run beside this one never sees half of it.
    const work = mkdtempSync(join(maestroCache(), 'installing-'))
    try {
      await download(url, join(work, 'maestro.zip'), checksum)
      await run('unzip', ['-q', join(work, 'maestro.zip'), '-d', join(work, version)])
      try {
        renameSync(join(work, version), folder)
      } catch (error) {
        // Another run installed it meanwhile.
        if (!existsSync(bin)) throw error
      }
    } finally {
      rmSync(work, { recursive: true, force: true })
    }
    dropUnused(version)
  }
  // Its last use, which dropUnused goes by.
  utimesSync(folder, new Date(), new Date())
  return bin
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  maestroBin().then(console.log, (error) => {
    console.error(error.message)
    process.exit(1)
  })
}
