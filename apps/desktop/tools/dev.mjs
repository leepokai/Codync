// `npm run dev`. The main checkout runs the default Codync Dev (its background host on 19223,
// ~/.codync-dev). A linked worktree runs a sandbox beside it instead: host data in
// ~/.codync-dev-<name>, a port kept in that folder's sandbox.json, its own app data, and a host
// this run builds, starts and stops, its lead bot's Check in paused (lead-check-in.mjs).
// Flags (`npm run dev -- --list`): --shared takes the default
// Codync Dev from a worktree, --sandbox runs a sandbox from the main checkout, --name <name> runs
// the sandbox of that name, --cloud lets the sandbox use the dev cloud, --local-cloud gives it its own
// local cloud (the default on a branch that changes cloud/: local-cloud.mjs), --cdp opens the
// DevTools protocol on the sandbox port + 10000, gives the host the stand-in agent CLIs and keeps
// the app's windows off the screen (--headed shows them), --onboarding shows the welcome flow (a
// sandbox starts past it), --list shows every sandbox (and Clerk test accounts no sandbox here owns),
// --prune --name <name> stops just that sandbox and its Android emulator, keeping data.
// --prune alone first cleans up merged worktrees, what removals cut short left, what removed worktrees left running and
// the test devices no session holds (tools/cleanup-dev-leftovers.py), then deletes the sandboxes whose worktree is gone
// with their Clerk test accounts and iPhone simulators, then those ownerless accounts, and exits 1 unless every
// account is gone (prune.mjs).
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, openSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { homedir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { deleteTestAccount, deleteUser, listUsers, mintTicket, thisComputer } from './dev-account.mjs'
import { pruneOrphanAccounts, pruneSandboxes, worktreeGone } from './prune.mjs'
import { changesCloud, sandboxCloud } from './local-cloud.mjs'
import { pauseCheckIn } from './lead-check-in.mjs'
import { avdExists, avdName, deleteAvd, serialOf } from '../../../tools/android-emulator.mjs'
import { SANDBOX_PREFIX, sandboxCloudMode, sandboxName, sandboxPorts, sandboxSimulator } from '../src/shared/dev-sandbox.ts'

const desktop = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const root = resolve(desktop, '../..')
const windows = process.platform === 'win32'
const { values: flags } = parseArgs({
  options: {
    shared: { type: 'boolean' }, sandbox: { type: 'boolean' }, name: { type: 'string' },
    cloud: { type: 'boolean' }, 'local-cloud': { type: 'boolean' }, onboarding: { type: 'boolean' }, cdp: { type: 'boolean' }, headed: { type: 'boolean' }, list: { type: 'boolean' }, prune: { type: 'boolean' },
  },
})

/** The environment for the host and the app: the Clerk secret key stays in this script, since the host hands its
 *  environment to every agent it runs. So does the login profile mark of an agent this was started from
 *  (`CODYNC_AGENT_ACCOUNT`): passed on, the sandbox's agents on their default login would take it for a profile's. */
function childEnv() {
  const { CODYNC_CLERK_SECRET_KEY: _key, CODYNC_AGENT_ACCOUNT: _profile, ...env } = process.env
  return env
}

function fail(message) {
  console.error(message)
  process.exit(1)
}

function run(cmd, args, env = process.env) {
  if (spawnSync(cmd, args, { stdio: 'inherit', env }).status !== 0) fail(`${basename(cmd)} ${args.join(' ')} failed.`)
}

/** Every sandbox on this computer: a `~/.codync-dev-<name>` folder with a sandbox.json. */
function sandboxes() {
  return readdirSync(homedir())
    .filter((folder) => folder.startsWith(SANDBOX_PREFIX) && existsSync(join(homedir(), folder, 'sandbox.json')))
    .map((folder) => {
      const home = join(homedir(), folder)
      return { name: folder.slice(SANDBOX_PREFIX.length), home, ...JSON.parse(readFileSync(join(home, 'sandbox.json'), 'utf8')) }
    })
}

const answers = (port) => fetch(`http://127.0.0.1:${port}/health`, { signal: AbortSignal.timeout(1000) }).then((r) => r.ok, () => false)

/** The host listens on every IPv4 interface, so that is where the port must be free (`::` and loopback can bind beside it). */
const bindable = (port) => new Promise((done) => {
  const server = createServer().once('error', () => done(false))
  server.listen(port, '0.0.0.0', () => server.close(() => done(true)))
})
const isFree = async (port) => (await bindable(port)) && !(await answers(port))

async function firstFreePort() {
  for (const port of sandboxPorts(sandboxes().map((s) => s.port))) if (await isFree(port)) return port
  return fail('Every sandbox port (19300-19399) is taken. Delete old sandboxes: npm run dev -- --prune (it needs CODYNC_CLERK_SECRET_KEY; without it delete the ~/.codync-dev-<name> folders and their Codync <name> simulators by hand)')
}

/** The host this worktree's code builds (or `CODYNC_HOST_BIN`), compiled for Codync Dev. */
function buildHost() {
  if (process.env.CODYNC_HOST_BIN) return process.env.CODYNC_HOST_BIN
  if (process.platform === 'linux') {
    run('cargo', ['build', '--manifest-path', join(root, 'host/Cargo.toml')], { ...process.env, CODYNC_ENV: 'dev' })
    return join(process.env.CARGO_TARGET_DIR ?? join(root, 'host/target'), 'debug/codync-host')
  }
  run(process.execPath, [join(desktop, 'tools/native-host.mjs'), 'dev'])
  return join(desktop, 'build/native', windows ? 'codync-host.exe' : 'codync-host')
}

/** electron-vite leaves Electron running when it stops alone, so the app gets its own process group and stops as a whole. */
function startApp(env = process.env) {
  const child = spawn('electron-vite', ['dev'], { env, stdio: 'inherit', shell: windows, detached: !windows })
  const stop = () => {
    if (windows) return void spawnSync('taskkill', ['/pid', String(child.pid), '/t', '/f'])
    try {
      process.kill(-child.pid, 'SIGTERM')
    } catch (e) {
      // ESRCH: the group is gone. EPERM: macOS answers this for a group left with only zombies (Electron quit at once).
      if (e.code !== 'ESRCH' && e.code !== 'EPERM') throw e
    }
  }
  return { child, stop }
}

function simctl(...args) {
  const r = spawnSync('xcrun', ['simctl', ...args], { encoding: 'utf8' })
  if (r.status !== 0) throw new Error(`xcrun simctl ${args[0]}: ${r.error?.message ?? (r.stderr || r.stdout).trim()}`)
  return r.stdout
}

/** The sandbox's iPhone simulators: none off macOS or without Xcode (the Command Line Tools have no simctl). */
function sandboxSimulators(name) {
  if (process.platform !== 'darwin' || spawnSync('xcrun', ['--find', 'simctl']).status !== 0) return []
  return Object.values(JSON.parse(simctl('list', 'devices', '--json')).devices).flat().filter((d) => d.name === sandboxSimulator(name))
}

/** Deletes the sandbox's iPhone simulators and Android emulator; true when there were any. Async, so a failure reaches the prune step's `.catch`. */
async function deleteSimulators(name) {
  const mine = sandboxSimulators(name)
  for (const { udid, state } of mine) {
    if (state !== 'Shutdown') simctl('shutdown', udid)
    simctl('delete', udid)
  }
  return (await deleteAvd(avdName(name))) || mine.length > 0
}

/** The sandbox's simulator once it exists (its udid is what `phone-account --ios` takes), else the command that creates it, to run once: simctl allows two of a name. */
function simulatorHint(name) {
  try {
    const [existing] = sandboxSimulators(name)
    if (existing) return `"${existing.name}" ${existing.udid}`
  } catch (e) {
    console.error(`Simulator lookup skipped: ${e.message}`)
  }
  return `xcrun simctl create "${sandboxSimulator(name)}" "iPhone 17"`
}

/** The sandbox's Android emulator once it runs (its serial is what `phone-account --android` takes), else the command that boots it, making it first. */
function emulatorHint(name) {
  const avd = avdName(name)
  const serial = serialOf(avd)
  if (serial) return `"${avd}" ${serial}`
  return `node tools/android-emulator.mjs start ${name}${avdExists(avd) ? '' : '  (makes "' + avd + '" first)'}`
}

/** --list shows every sandbox and the Clerk test accounts no sandbox here owns; --prune stops what removed worktrees left running, deletes the sandboxes whose worktree is gone, then those accounts, and exits 1 when anything stayed. */
async function listAndPrune() {
  // First: a gone worktree's host still running would keep its sandbox. A worktree whose `.git` went is gone too: what
  // a removal cut short leaves.
  let ok = leftovers()
  const all = await Promise.all(sandboxes().map(async (s) => ({ ...s, running: await answers(s.port), gone: worktreeGone(s.worktree, existsSync) })))
  if (flags.list) {
    for (const s of all) console.log(`${s.name.padEnd(28)} ${String(s.port).padEnd(6)} ${(s.running ? 'running' : 'stopped').padEnd(8)} ${s.worktree}${s.gone ? ' (gone)' : ''}`)
  }
  const out = { log: console.log, error: console.error }
  if (flags.prune) {
    const remove = (home) => rmSync(home, { recursive: true, force: true })
    ok = (await pruneSandboxes(all.filter((s) => s.gone && !s.running), { deleteAccount: deleteTestAccount, deleteSimulators, remove, ...out })) && ok
  }
  // After the prune, so the accounts of sandboxes it kept still have their folder.
  const accounts = await pruneOrphanAccounts(() => sandboxes().map((s) => s.name), { computer: thisComputer, listUsers, deleteUser, ...out }, { dryRun: !flags.prune })
  if (flags.prune && !(ok && accounts)) {
    console.error('The cleanup is not done (see above): a sandbox is only cleaned up once its Clerk test account is deleted.')
    process.exitCode = 1
  }
}

/** Merged worktrees and what removals cut short left, what removed worktrees left running, orphan simulators and the
 *  test devices no session holds: cleaned up with --prune, listed with --list (tools/cleanup-dev-leftovers.py, which
 *  never touches the main checkout, its Codync Dev or an agent; it skips this when it runs --prune itself). False when
 *  it failed. */
function leftovers() {
  if (windows || process.env.CODYNC_CLEANUP_RUNNING) return true
  const steps = 'worktrees,processes,simulators,devices'
  const args = [join(root, 'tools/cleanup-dev-leftovers.py'), '--only', steps, ...(flags.prune ? ['--apply'] : [])]
  return spawnSync('python3', ['-I', ...args], { stdio: 'inherit' }).status === 0
}

async function sandbox() {
  const name = sandboxName(flags.name ?? basename(root))
  const home = join(homedir(), SANDBOX_PREFIX + name)
  const recordFile = join(home, 'sandbox.json')
  const record = existsSync(recordFile) ? JSON.parse(readFileSync(recordFile, 'utf8')) : null
  if (record && resolve(record.worktree) !== root) fail(`The sandbox ${name} belongs to ${record.worktree}. Pick another one: npm run dev -- --name <name>`)
  const port = record?.port ?? (await firstFreePort())
  if (!(await isFree(port))) {
    fail(`Port ${port} of the sandbox ${name} is in use: another npm run dev runs this sandbox, or an earlier run left its host running. Stop that process, or run another sandbox with --name <name>.`)
  }
  mkdirSync(home, { recursive: true })
  // Written at every start: `headless` tells the e2e specs whether this run keeps its windows off the screen.
  const headless = Boolean(flags.cdp) && !flags.headed
  const saveRecord = (hostPid, appGroup) => writeFileSync(recordFile, `${JSON.stringify({ worktree: root, port, headless, hostPid, appGroup }, null, 2)}\n`)
  saveRecord()

  const host = buildHost()
  const log = join(home, 'host.log')
  let hostProcess = null
  let app = null
  let cloud = null
  let stopping = false
  // 1 once Check in couldn't be paused.
  let failure = 0
  const stop = (code) => {
    stopping = true
    // Still starting the local cloud: exiting stops it (local-cloud.mjs).
    if (!hostProcess) process.exit(code)
    hostProcess.kill()
    app?.stop()
    cloud.stop()
    process.exitCode = failure || code
  }
  /** Whether the host answers, asked up to `tries` times more, half a second apart, unless the sandbox is stopping. */
  const hostAnswers = async (tries) => {
    while (!stopping) {
      if (await answers(port)) return true
      if (tries-- === 0) return false
      await delay(500)
    }
    return false
  }
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => stop(130))
  const mode = sandboxCloudMode({ cloud: flags.cloud, localCloud: flags['local-cloud'], changesCloud: changesCloud(root), windows })
  cloud = await sandboxCloud({ mode, root, home, port }).catch((e) => fail(`Local cloud: ${e.message}`))
  // CODYNC_VAULT: the credential key goes with the sandbox folder, so Keychain neither keeps it nor asks about it.
  const hostEnv = { ...childEnv(), CODYNC_HOME: home, CODYNC_VAULT: 'folder', ...cloud.hostEnv }
  // A sandbox's screen.sock gets the stand-in screen helper (e2e/screen-helper-stand-in.mjs), never Codync Screen, which
  // connects only to Codync Dev's own data folder: the sandbox's development host takes an unsigned helper
  // (host/src/screen/peer.rs). Production hosts ignore this.
  hostEnv.CODYNC_SCREEN_HELPER_UNVERIFIED = '1'
  // --cdp: the stand-in agent CLIs lead the host's search path, ahead of the login shell's too
  // (CODYNC_PATH_FIRST), so the specs sign no real agent in (host/tests/fixtures/bin/README.md).
  // They are scripts: not on Windows.
  if (flags.cdp && !windows) hostEnv.CODYNC_PATH_FIRST = join(root, 'host/tests/fixtures/bin')
  // --cdp: the host reads itself online by its own port, so a stand-in agent's failure never waits for this
  // machine's network (host/src/agent/fallback/network.rs).
  if (flags.cdp) hostEnv.CODYNC_NET_PROBE = `127.0.0.1:${port}`
  // --cdp: the host never reads the plan of this computer's own agent logins, so the usage a spec or flow posts
  // through Claude's status line is the only reading, whatever this machine's account has used (host/src/usage).
  if (flags.cdp) hostEnv.CODYNC_DEFAULT_LOGIN_USAGE = 'off'
  // --cdp: the host downloads, installs and starts no real agent's registry build or install script, and notes each
  // refusal in this file, so the spec that tried fails, named by the e2e reporter (e2e/real-agent-guard.ts,
  // host/crates/agent/src/real_agents.rs). A new refusal starts with the sandbox's own file.
  if (flags.cdp) {
    hostEnv.CODYNC_REFUSE_REAL_AGENTS = join(home, 'refused-real-agents.log')
    rmSync(hostEnv.CODYNC_REFUSE_REAL_AGENTS, { force: true })
  }
  const out = openSync(log, 'a')
  hostProcess = spawn(host, ['serve', '--port', String(port)], { env: hostEnv, stdio: ['ignore', out, out] })
  if (hostProcess.pid) saveRecord(hostProcess.pid)
  hostProcess.on('error', (e) => fail(`Couldn't start ${host}: ${e.message}`))
  hostProcess.on('exit', (code) => {
    if (stopping) return
    console.error(`The sandbox host stopped (exit ${code}). See ${log}`)
    stop(1)
  })
  if (!(await hostAnswers(60))) {
    if (stopping) return
    console.error(`The sandbox host didn't answer within 30 seconds. See ${log}`)
    return stop(1)
  }
  // Beside the rest of the start: the host makes the lead bot once it knows this computer's agents, on a first start
  // after a download. A sandbox that can't pause it stops, or it would run on this computer's own agent login.
  pauseCheckIn({ port, home }).then(
    (wasOn) => wasOn && console.log("The lead bot's Check in is paused: in a sandbox it would run on this computer's own agent login."),
    async (e) => {
      // A host that stopped says so above, once it has ended: its connections close first. A busy one answers late.
      await hostAnswers(20)
      if (stopping) return
      console.error(`Couldn't pause the lead bot's Check in, which would run on this computer's own agent login: ${e.message}`)
      failure = 1
      stop(failure)
    },
  )

  const cdp = flags.cdp ? port + 10000 : null
  const command = `CODYNC_HOME="${home}" "${host}"`
  console.log(`\nCodync Dev (${name}): a sandbox on port ${port}, data in ${home}${cloud.note}`)
  console.log(`  pair a phone or simulator  ${command} pair --port ${port}`)
  if (process.platform === 'darwin') console.log(`  its iPhone simulator       ${simulatorHint(name)}`)
  console.log(`  its Android emulator       ${emulatorHint(name)}`)
  console.log(`  terminal UI                ${command} tui --port ${port}`)
  if (cdp) console.log(`  DevTools protocol          127.0.0.1:${cdp}`)
  for (const hint of cloud.hints) console.log(hint)
  console.log('')
  const appEnv = {
    ...childEnv(), CODYNC_HOME: home, CODYNC_PORT: String(port), ...cloud.appEnv,
    ...(cdp ? { CODYNC_REMOTE_DEBUG: String(cdp) } : {}),
    // An e2e sandbox keeps its windows off the screen unless asked to show them (src/main/headless.ts).
    ...(headless ? { CODYNC_HEADLESS: '1' } : {}),
    CODYNC_DEV_ONBOARDING: flags.onboarding ? 'reset' : 'skip',
  }
  // The app trades the token only while it has no active session, so a signed-out or expired sandbox signs in again.
  const account = await mintTicket(name).catch((e) => console.error(`Test account skipped: ${e.message}`))
  if (stopping) return
  if (account) {
    appEnv.CODYNC_DEV_SIGN_IN_TICKET = account.token
    console.log(`  test account               ${account.email}`)
    console.log(`  sign a phone into it       npm run phone-account -- --ios <simulator udid> | --android <adb serial> --name ${name}\n`)
  }
  app = startApp(appEnv)
  if (cdp && !windows) saveRecord(hostProcess.pid, app.child.pid)
  app.child.on('exit', (code) => stop(code ?? 0))
  app.child.on('error', (e) => {
    console.error(`Couldn't start electron-vite: ${e.message}`)
    stop(1)
  })
}

if (flags.prune && flags.name !== undefined) {
  if (flags.list || !flags.name || flags.name !== sandboxName(flags.name)) fail('Use --prune --name <exact sandbox name> without --list.')
  run(process.execPath, [join(root, 'tools/stop-port.mjs'), '--sandbox', '--dir', root, '--name', flags.name])
} else if (flags.list || flags.prune) {
  await listAndPrune()
} else {
  if (flags.shared && (flags.sandbox || flags.name)) fail('--shared runs the default Codync Dev: leave out --sandbox and --name.')
  if (flags.cloud && flags['local-cloud']) fail('Pick one cloud: --cloud (the dev cloud) or --local-cloud (the sandbox\'s own).')
  if (flags['local-cloud'] && windows) fail('The sandbox\'s own local cloud doesn\'t run on Windows yet: test a cloud/ change on macOS or Linux.')
  run(process.execPath, [join(desktop, 'tools/account-config.mjs'), 'dev'])
  // A fresh `npm ci` (a new worktree) can leave Electron's binary undownloaded.
  if (!existsSync(join(desktop, 'node_modules/electron/path.txt'))) run(process.execPath, [join(desktop, 'node_modules/electron/install.js')])
  const mainCheckout = statSync(join(root, '.git')).isDirectory()
  if (flags.sandbox || flags.name || (!mainCheckout && !flags.shared)) {
    await sandbox()
  } else if (flags['local-cloud']) {
    fail('--local-cloud runs in a sandbox: add --sandbox, or leave out --shared.')
  } else {
    const { child, stop } = startApp()
    for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, stop)
    child.on('error', (e) => fail(`Couldn't start electron-vite: ${e.message}`))
    child.on('exit', (code) => {
      stop()
      process.exitCode = code ?? 1
    })
  }
}
