#!/usr/bin/env node
// Runs a test command in a new, empty home folder, so no test reads or writes the real one (~/.codync's token, the
// agents' logins, ~/.ssh): docs/guides/test-stack/host-tests.md#tests-never-see-the-real-home.
//
//   node tools/temp-home.mjs <command> [args…]        e.g. node tools/temp-home.mjs cargo nextest run --workspace
//
// HOME (and USERPROFILE on Windows) point at the new folder, CODYNC_TEST_HOME names it so the tests' guards can check
// they got it (tools/temp-home-guard.mjs, the host's `tests_run_in_a_temporary_home`), and the toolchains that live
// in the real home (cargo, rustup) keep their folders. The folder is deleted afterwards; the exit status is the
// command's.
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir, userInfo } from 'node:os'
import { isAbsolute, join, relative, resolve, win32 } from 'node:path'
import { fileURLToPath } from 'node:url'

/**
 * What a Codync bot's shell carries: its host's data folder, which tests would read and write, the bot it runs for, and
 * the agent login it runs on (its account and Claude Code's config folder, which hold a real login).
 */
const BOT_SHELL = ['CODYNC_HOME', 'CODYNC_BOT', 'CODYNC_AGENT_ACCOUNT', 'CLAUDE_CONFIG_DIR']

export const XDG = ['XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_STATE_HOME', 'XDG_CACHE_HOME']

const inside = (dir, root, path = { relative, isAbsolute }) => {
  const rel = path.relative(root, dir)
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel))
}

/**
 * Where the temporary home goes: the system's temporary folder, unless that is inside the real home. Windows keeps it
 * there by default (`%USERPROFILE%\\AppData\\Local\\Temp`), so there it moves to `codync-test-homes` at the system
 * drive's root, which every signed-in user may create.
 */
export function tempBase(tmp, real, platform = process.platform, env = process.env) {
  if (platform !== 'win32' || !inside(tmp, real, win32)) return tmp
  return win32.join(`${env.SystemDrive ?? 'C:'}\\`, 'codync-test-homes')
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
  for (const key of BOT_SHELL) delete out[key]
  return out
}

/**
 * What a new home has before anything runs in it: on Windows `AppData\\Local`, without which Chrome can't make its
 * sandbox's profile, so its network process ends at each start and drops the pages being opened.
 */
export function furnish(home, platform = process.platform) {
  if (platform === 'win32') mkdirSync(join(home, 'AppData', 'Local'), { recursive: true })
}

const main = () => {
  const [command, ...args] = process.argv.slice(2)
  if (!command) {
    console.error('usage: node tools/temp-home.mjs <command> [args…]')
    return 2
  }
  const real = userInfo().homedir
  const base = tempBase(tmpdir(), real)
  mkdirSync(base, { recursive: true })
  const home = realpathSync(mkdtempSync(join(base, 'codync-test-home-')))
  if (inside(home, real)) {
    console.error(`temp-home: the temporary folder ${home} is inside the real home ${real}: set TMPDIR elsewhere`)
    return 2
  }
  try {
    furnish(home)
    const run = spawnSync(command, args, { stdio: 'inherit', env: testEnv(process.env, home, real), shell: process.platform === 'win32' })
    if (run.error) throw run.error
    return run.status ?? 1
  } finally {
    rmSync(home, { recursive: true, force: true })
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exit(main())
