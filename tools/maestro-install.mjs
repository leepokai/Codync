#!/usr/bin/env node
// The Maestro our flows are written against: tools/maestro.json names its version and its release archive's checksum,
// for this computer and for CI alike (docs/guides/dependency-updates/tools.md#command-line-tools-we-download).
//
//   node tools/maestro-install.mjs   prints the path of its `maestro`, downloaded from GitHub first when it isn't here
//
// It is in ~/.cache/codync-maestro; the `maestro` on the PATH (~/.maestro) is neither used nor changed.
import { readFileSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { pinnedTool } from './pinned-tool.mjs'

const { version, sha256 } = JSON.parse(readFileSync(join(import.meta.dirname, 'maestro.json'), 'utf8'))
const RELEASE = `https://github.com/mobile-dev-inc/Maestro/releases/download/cli-${version}/maestro.zip`
/** Where this computer keeps its Maestro versions, and the runs' queue (work-queue.mjs). */
export const maestroCache = () => join(homedir(), '.cache/codync-maestro')

/** The path of the pinned version's `maestro`, installed first when it is missing. */
export const maestroBin = ({ url = RELEASE, checksum = sha256 } = {}) =>
  pinnedTool({ name: 'Maestro', size: '350 MB', cache: maestroCache(), version, url, checksum, bin: 'maestro/bin/maestro' })

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  maestroBin().then(console.log, (error) => {
    console.error(error.message)
    process.exit(1)
  })
}
