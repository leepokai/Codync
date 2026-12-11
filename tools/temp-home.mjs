#!/usr/bin/env node
// Runs a test command in a new, empty home folder, so no test reads or writes the real one (~/.codync's token, the
// agents' logins, ~/.ssh): docs/guides/test-stack.md#tests-never-see-the-real-home.
//
//   node tools/temp-home.mjs <command> [args…]        e.g. node tools/temp-home.mjs cargo nextest run --workspace
//
// HOME (and USERPROFILE on Windows) point at the new folder, CODYNC_TEST_HOME names it so the tests' guards can check
// they got it (tools/temp-home-guard.mjs, the host's `tests_run_in_a_temporary_home`), and the toolchains that live
// in the real home (cargo, rustup) keep their folders. The folder is deleted afterwards; the exit status is the
// command's.
import { spawnSync } from 'node:child_process'
import { mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir, userInfo } from 'node:os'
import { isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const XDG = ['XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_STATE_HOME', 'XDG_CACHE_HOME']

const inside = (dir, root) => {
  const rel = relative(root, dir)
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel))
}

/** The environment a test command gets: `home` as its home, nothing else pointing into `real`. */
export function testEnv(env, home, real, platform = process.platform) {
  const out = { ...env, HOME: home, CODYNC_TEST_HOME: home }
  if (platform === 'win32') out.USERPROFILE = home
  // cargo and rustup find their toolchains through these; without them a new home has none.
  out.CARGO_HOME ??= join(real, '.cargo')
  out.RUSTUP_HOME ??= join(real, '.rustup')
  // An XDG folder in the real home would let a test reach it after all.
  for (const key of XDG) if (out[key] && inside(out[key], real)) delete out[key]
  return out
}

const main = () => {
  const [command, ...args] = process.argv.slice(2)
  if (!command) {
    console.error('usage: node tools/temp-home.mjs <command> [args…]')
    return 2
  }
  const real = userInfo().homedir
  const home = realpathSync(mkdtempSync(join(tmpdir(), 'codync-test-home-')))
  if (inside(home, real)) {
    console.error(`temp-home: the temporary folder ${home} is inside the real home ${real}: set TMPDIR elsewhere`)
    return 2
  }
  try {
    const run = spawnSync(command, args, { stdio: 'inherit', env: testEnv(process.env, home, real), shell: process.platform === 'win32' })
    if (run.error) throw run.error
    return run.status ?? 1
  } finally {
    rmSync(home, { recursive: true, force: true })
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exit(main())
