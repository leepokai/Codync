#!/usr/bin/env node
// Runs the Maestro flows of some tags on this worktree's phones, set up the way the flows need
// (docs/guides/test-stack.md#phones-maestro):
//
//   node tools/maestro-run.mjs --tags smoke,tasks [--devices "<simulator udid>,<adb serial>"] [--dry-run]
//   node tools/maestro-run.mjs --flows tasks.yaml,new-session.yaml   (those flows only, set up the same way)
//   node tools/maestro-run.mjs --android-sandboxes a,b --tags onboarding (split between two local Android hosts)
//   CI (.github/workflows/android-e2e.yml) adds: --all (every flow), --ci (leave out the flows whose header says
//   `# maestro-run: not in CI`), --state clearing|keeping (only the flows that do or don't clear the app's state),
//   --shard 2/6 (every sixth flow, from the second), --retries 1 (run the flows that failed once more),
//   --repeat 3 (every flow that many times, for a burn-in: docs/guides/test-stack.md#burn-in),
//   --results <file> (append each flow's outcome per attempt, a JSON line, for tools/ci-e2e-summary.mjs) and
//   --not-run <why> (run nothing: note each flow as not run, and why, in the results, and exit 1).
//
// - Every flow gets the sandbox's HOST_PORT and HOST_TOKEN, and the stand-in agents its header names
//   (`-e TASK_AGENT="$PWD/host/tests/fixtures/work_agent.py"`): one Maestro `-e` holds one value for every flow of a
//   run, so flows naming the same variable for different scripts (FIXTURE_AGENT) go in runs of their own.
// - Flows that clear the app's state (`clearState: true`: welcome, continue-without-account, sign-in-cancel, …) sign the
//   phone out and unpair it, which every other flow needs: they run last, in a run of their own, after the iPhone
//   simulators' Keychain is emptied (clearing the app keeps its Keychain on iOS, and with it the sign-in), with those
//   simulators' Reduce Motion on (the welcome screen they open never stops moving).
// - Flows whose header says `# maestro-run: alone` (they read state of the host's that the other phone's flows change,
//   such as Claude Code's usage) run on one phone at a time, with nothing beside them, after the shared runs.
// - A flow whose header names a setup script (`# maestro-run: setup chain-continue-setup.mjs`, beside the flow) gets a
//   run of its own: the script starts first with the sandbox's port, token and data folder, prints `ready` or the `-e KEY=value`
//   line the flow needs, stays up through the run and is stopped (SIGTERM, which cleans up after it) once the run ends.
// - Flows whose header asks for a value only a person can give (`-e LOGIN_PROFILE=<…>`) run without it
//   (they sit out, as their header says) unless it is in the environment.
// - One batch per Mac (including --android-sandboxes a,b): the run holds the Maestro lock (/private/tmp/claude-<uid>/maestro.lock).
//
// Exits non-zero when a run fails; prints each run's command first.
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir, userInfo } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { avdName, emulators, serialOf } from './android-emulator.mjs'

const root = resolve(import.meta.dirname, '..')
const flowsDir = join(root, 'apps/maestro')
/** The iPhone app the flows drive (`appId` in their headers). */
const IOS_APP = 'com.pokai.Codync.ios.dev'
/** iOS's Reduce Motion setting, as `defaults` names it (`simctl ui` has no switch for it). */
const REDUCE_MOTION = ['com.apple.Accessibility', 'ReduceMotionEnabled']
/** Where iOS keeps its answers to "Open in …?": who hands it the link (simctl, which Maestro's `openLink` runs) and the link's scheme, then the app that may have it. */
const LINK_ANSWER = ['com.apple.launchservices.schemeapproval', 'com.apple.CoreSimulator.CoreSimulatorBridge-->codync-dev', IOS_APP]

/**
 * A flow's tags, the `-e` variables its header names (KEY → value, null when a person must give it), whether it clears
 * the app's state, whether it runs alone (`# maestro-run: alone`), whether CI can't run it
 * (`# maestro-run: not in CI: <why>`) and the setup script it needs started first (`# maestro-run: setup <script>`).
 */
export function readFlow(text) {
  const [header] = text.split(/^---$/m)
  const tags = []
  let inTags = false
  for (const line of header.split('\n')) {
    if (/^tags:\s*$/.test(line)) inTags = true
    else if (inTags && /^\s+-\s+(\S+)/.test(line)) tags.push(line.match(/^\s+-\s+(\S+)/)[1])
    else if (inTags && line.trim() && !line.startsWith('#')) inTags = false
  }
  const env = {}
  for (const [, key, value] of header.matchAll(/-e ([A-Z][A-Z0-9_]*)=("[^"]*"|\S+)/g)) {
    if (key === 'HOST_PORT' || key === 'HOST_TOKEN') continue
    const path = value.match(/^"\$PWD\/([^"]+)"$/)
    env[key] = path ? join(root, path[1]) : null
  }
  const clearsState = text.split('\n').some((line) => /^\s*clearState:\s*true\b/.test(line))
  const alone = /^# maestro-run: alone\b/m.test(header)
  const notInCI = /^# maestro-run: not in CI\b/m.test(header)
  const setup = header.match(/^# maestro-run: setup (\S+)/m)?.[1] ?? null
  return { tags, env, clearsState, alone, notInCI, setup }
}

/** `flows` narrowed as `--ci`, `--state` and `--shard i/n` ask. */
export function narrow(flows, { ci, state, shard }) {
  if (state && state !== 'clearing' && state !== 'keeping') throw new Error(`--state is clearing or keeping, not ${state}.`)
  const kept = flows.filter((f) => !(ci && f.notInCI) && (!state || f.clearsState === (state === 'clearing')))
  if (!shard) return kept
  const [index, count] = shard.split('/').map(Number)
  if (!(Number.isInteger(index) && Number.isInteger(count) && index >= 1 && index <= count)) throw new Error(`--shard is <i>/<n> with i from 1 to n, not ${shard}.`)
  return kept.filter((_, at) => at % count === index - 1)
}

/** The names of the flows a Maestro JUnit report marks as failed. */
export function failedFlows(report) {
  return report.split('<testcase ').slice(1).filter((testcase) => testcase.split('</testcase>')[0].includes('<failure'))
    .map((testcase) => testcase.match(/\bname="([^"]*)"/)?.[1]).filter(Boolean)
}

/**
 * Whether a Maestro JUnit report says its driver went away mid-run: once it does, every flow after it fails the same
 * way ("Failed to connect to /127.0.0.1:7001", the iPhone app no longer launching) until the phone starts afresh.
 */
export function driverLost(report) {
  return /Failed to connect to \/127\.0\.0\.1:7001|Unable to launch app|driver not ready in time/.test(report ?? '')
}

/** Whether the simulators are booted again after a failed attempt: always before a retry (the driver can die after its
 * last flow without the report saying so), else when the report shows it gone. */
export function needsReboot(left, reached, report) {
  return left > 0 || reached.every((o) => o.unreported) || driverLost(report)
}

/** `--retries` as a count: a whole number from 0, else an error (the retry loop stops only at exactly 0). */
export function retryCount(value = '0') {
  if (!/^\d+$/.test(value)) throw new Error(`--retries is a whole number from 0, not ${value}.`)
  return Number(value)
}

/** `runs`, `--repeat` times over (once without it). */
export function repeated(runs, value = '1') {
  if (!/^[1-9]\d*$/.test(value)) throw new Error(`--repeat is a whole number from 1, not ${value}.`)
  return Array.from({ length: Number(value) }, () => runs).flat()
}

/**
 * Each of `files`' outcome in one attempt, from its Maestro JUnit report (null when Maestro wrote none) and whether
 * the attempt `passed`.
 */
export function outcomes(files, report, passed) {
  const failed = report === null ? [] : failedFlows(report)
  const named = files.map((file) => ({ flow: basename(file), ok: !failed.some((name) => basename(name, '.yaml') === basename(file, '.yaml')) }))
  // A failed attempt whose report names none of them (no report, or Maestro died first) failed them all.
  if (passed || named.some((o) => !o.ok)) return named
  return named.map(({ flow }) => ({ flow, ok: false, unreported: true }))
}

/**
 * Runs `files` with `maestro <args>`, and what failed once more per retry (the JUnit report names it; without one,
 * all of them). Appends each attempt's outcomes to `results` when given. Returns whether everything passed in the end.
 */
async function maestro(args, files, retries, results, lane) {
  for (let attempt = 1, left = retries; ; attempt += 1, left -= 1) {
    lane?.signal.throwIfAborted()
    if (lane && serialOf(avdName(lane.name)) !== lane.serial) throw new Error(`Android device changed for ${lane.name}.`)
    const attemptDir = lane && mkdtempSync(join(lane.dir, 'attempt-'))
    const extra = lane ? ['--driver-host-port', String(lane.port), '--debug-output', attemptDir, '--test-output-dir', attemptDir] : []
    const xml = lane ? join(attemptDir, 'report.xml') : join(tmpdir(), `maestro-report-${process.pid}.xml`)
    if (!lane) rmSync(xml, { force: true })
    const command = [...args, ...extra, '--format', 'junit', '--output', xml, ...files]
    const passed = lane ? await runAndroid(command, attemptDir, lane.signal) : spawnSync('maestro', command, { stdio: 'inherit' }).status === 0
    const text = existsSync(xml) ? readFileSync(xml, 'utf8') : null
    const reached = outcomes(files, text, passed)
    if (results) appendFileSync(results, reached.map((o) => `${JSON.stringify({ ...o, attempt })}\n`).join(''))
    if (passed) return true
    // The driver is gone: no report (it never came up, as after an app crash on CI: "iOS driver not ready in time" on
    // every run after it, pairing included) or one saying so. A fresh boot gives the next attempt or run a working one.
    if (needsReboot(left, reached, text)) rebootSimulators(args[args.indexOf('--device') + 1].split(','))
    if (!left) return false
    const failed = text ? failedFlows(text) : []
    const again = files.filter((file) => failed.some((name) => basename(name, '.yaml') === basename(file, '.yaml')))
    if (again.length) files = again
    console.log(`\n== Retrying ${files.map((f) => basename(f)).join(', ')}`)
  }
}

/** The iPhone simulators among Maestro's `ids` (none off a Mac; an Android serial isn't one). */
function simulators(ids) {
  if (process.platform !== 'darwin') return []
  const known = Object.values(JSON.parse(output('xcrun', ['simctl', 'list', 'devices', '-j'])).devices).flat()
  return ids.filter((id) => known.some((d) => d.udid === id))
}

/** The iPhone simulators among Maestro's `ids`, which are booted again (an Android serial is left as it is). */
function rebootSimulators(ids) {
  for (const id of simulators(ids)) {
    console.log(`\n== Maestro's driver is gone: booting simulator ${id} again`)
    spawnSync('xcrun', ['simctl', 'shutdown', id], { stdio: 'inherit' })
    spawnSync('xcrun', ['simctl', 'bootstatus', id, '-b'], { stdio: 'inherit' })
  }
}

/**
 * Answers iOS's "Open in “Codync Dev”?" on the iPhone simulators among `ids` before the flows open their links, as a tap
 * on Open would. Left to a flow, it can come up after the flow has stopped looking for it, and then covers the screen for
 * every flow after that one too.
 */
function answerLinks(ids) {
  for (const id of simulators(ids)) execFileSync('xcrun', ['simctl', 'spawn', id, 'defaults', 'write', ...LINK_ANSWER], { stdio: 'inherit' })
}

/**
 * Empties the Keychain of the iPhone simulators among `ids`. Clearing an app's state reinstalls it, and iOS keeps an
 * app's Keychain across a reinstall, so a simulator signed in before came back signed in ("Connect a computer" in
 * place of the welcome); Android's clear takes the sign-in with it. The app is stopped first (status ignored: it may not
 * be running), so a running one can't write its session back.
 */
function resetKeychains(ids) {
  for (const id of simulators(ids)) {
    console.log(`\n== Emptying simulator ${id}'s Keychain, so the cleared app starts signed out`)
    spawnSync('xcrun', ['simctl', 'terminate', id, IOS_APP], { stdio: 'ignore' })
    execFileSync('xcrun', ['simctl', 'keychain', id, 'reset'], { stdio: 'inherit' })
  }
}

/** The `defaults` arguments that put iOS's Reduce Motion back to `before`, what `defaults read` printed (null: never set). */
export function reduceMotionBack(before) {
  return before === null ? ['delete', ...REDUCE_MOTION] : ['write', ...REDUCE_MOTION, '-bool', before.trim() === '1' ? 'true' : 'false']
}

/**
 * Turns Reduce Motion on for the iPhone simulators among `ids`; returns what puts each back. The flows that clear the
 * app sit on the welcome screen, whose bots never stop moving: without a GPU (CI's macOS runners) drawing them took the
 * whole machine, and one look at that screen up to three minutes (sign-in-cancel, 2026-12-16). Apps read it at launch.
 */
function stillWelcome(ids) {
  const defaults = (id, args, options) => spawnSync('xcrun', ['simctl', 'spawn', id, 'defaults', ...args], { encoding: 'utf8', ...options })
  const before = simulators(ids).map((id) => {
    const read = defaults(id, ['read', ...REDUCE_MOTION])
    defaults(id, ['write', ...REDUCE_MOTION, '-bool', 'true'], { stdio: 'inherit' })
    return [id, read.status === 0 ? read.stdout : null]
  })
  return () => before.forEach(([id, value]) => defaults(id, reduceMotionBack(value), { stdio: 'inherit' }))
}

/**
 * The runs `flows` need, in order: flows that keep the app's state, split so no two in one run name a variable for
 * different values; then each flow with a setup script; then each flow that runs alone (`alone`: one phone at a time);
 * then those that clear the state.
 */
export function planRuns(flows) {
  const runs = []
  const shared = () => ({ flows: [], env: {}, clearsState: false, alone: false, setup: null })
  const own = (flow) => Object.fromEntries(Object.entries(flow.env).filter(([, v]) => v !== null))
  for (const flow of flows.filter((f) => !f.clearsState && !f.alone && !f.setup)) {
    const fits = (run) => Object.entries(flow.env).every(([k, v]) => v === null || run.env[k] === undefined || run.env[k] === v)
    let run = runs.find(fits)
    if (!run) runs.push((run = shared()))
    run.flows.push(flow)
    for (const [k, v] of Object.entries(flow.env)) if (v !== null) run.env[k] = v
  }
  for (const flow of flows.filter((f) => f.setup && !f.clearsState)) runs.push({ flows: [flow], env: own(flow), clearsState: false, alone: false, setup: flow.setup })
  for (const flow of flows.filter((f) => f.alone && !f.clearsState && !f.setup)) runs.push({ flows: [flow], env: own(flow), clearsState: false, alone: true, setup: null })
  const clearing = flows.filter((f) => f.clearsState)
  if (clearing.length) runs.push({ flows: clearing, env: {}, clearsState: true, alone: false, setup: null })
  return runs
}

/** The flows of `apps/maestro` carrying any of `tags`, or named in `files`; with `all`, every one. */
function flowsWith(tags, files, all) {
  return readdirSync(flowsDir).filter((f) => f.endsWith('.yaml')).sort().map((file) => ({ file, ...readFlow(readFileSync(join(flowsDir, file), 'utf8')) }))
    .filter((flow) => all || files.includes(flow.file) || flow.tags.some((tag) => tags.includes(tag)))
}

/** This worktree's sandbox: its port and token (`npm run dev` in apps/desktop made it). */
function sandbox(name = basename(root).replace(/[^A-Za-z0-9._-]+/g, '-'), owned = false) {
  if (!/^[A-Za-z0-9._-]+$/.test(name)) throw new Error('Invalid sandbox name.')
  const home = join(homedir(), `.codync-dev-${name}`)
  const file = join(home, 'sandbox.json')
  if (!existsSync(file)) throw new Error(`No sandbox at ${home}: start it with \`npm run dev -- --cdp\` in apps/desktop.`)
  const { port, worktree, headless } = JSON.parse(readFileSync(file, 'utf8'))
  if (owned && (worktree !== root || !headless || !Number.isInteger(port) || port < 19300 || port > 19399)) {
    throw new Error(`Start ${name} in this worktree with npm run dev -- --cdp --name ${name}.`)
  }
  return { name, port, home, token: readFileSync(join(home, 'token'), 'utf8').trim() }
}

/**
 * The phone this computer walks, as Maestro's `--device` (docs/guides/test-stack.md#minimal-e2e-by-the-computers-os): on a
 * Mac the worktree's booted simulator `Codync <name>`, elsewhere its running emulator `codync-<name>`. CI covers the other phone;
 * `--devices` names any others.
 */
function devices(name) {
  if (process.platform === 'darwin') {
    const booted = output('xcrun', ['simctl', 'list', 'devices', 'booted', '-j'])
    const sim = booted && Object.values(JSON.parse(booted).devices).flat().find((d) => d.name === `Codync ${name}`)
    return [sim?.udid].filter(Boolean)
  }
  // CI's emulator (reactivecircus/android-emulator-runner) has its own AVD name and is the only one there.
  return [serialOf(avdName(name)) ?? (process.env.CI ? emulators()[0] : null)].filter(Boolean)
}

/** What `command` prints; null on a computer that doesn't have it (Linux has no `xcrun`). */
function output(command, args) {
  try {
    return execFileSync(command, args, { encoding: 'utf8' })
  } catch (error) {
    if (error.code === 'ENOENT') return null
    throw error
  }
}

/** Whether process `pid` still runs. */
function running(pid) {
  try {
    process.kill(pid, 0)
    return true
  } catch (error) {
    return error.code === 'EPERM'
  }
}

/** The `-e KEY=value` pairs in a setup script's output, as KEY → value. */
export function setupEnv(output) {
  return Object.fromEntries([...output.matchAll(/-e ([A-Z][A-Z0-9_]*)=(\S+)/g)].map(([, key, value]) => [key, value]))
}

/** Whether a setup script's output has a whole `ready` or `-e` line (a line still arriving could cut a value short). */
export function setupReady(output) {
  return /^(ready|-e .*)\r?\n/m.test(output)
}

/**
 * Starts a flow's setup script (apps/maestro/<script> <port> <token> <sandbox data folder>) and waits up to 3 minutes for its `ready` or
 * `-e` line.
 * Resolves to the variables it printed and its stop, which ends it with SIGTERM and waits for its cleanup.
 */
function startSetup(script, box) {
  const child = spawn(process.execPath, [join(flowsDir, script), String(box.port), box.token, box.home], { stdio: ['ignore', 'pipe', 'inherit'] })
  const exited = new Promise((done) => child.once('exit', done))
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM')
    // sleep-ok: the cap on waiting for the exit event, which resolves the race at once.
    await Promise.race([exited, new Promise((done) => setTimeout(done, 30_000))])
  }
  return new Promise((resolve, reject) => {
    let output = ''
    // sleep-ok: the deadline for the ready line, cleared the moment it arrives.
    const timer = setTimeout(() => stop().then(() => reject(new Error(`${script} printed no ready or -e line in 3 minutes.`))), 180_000)
    child.stdout.on('data', (chunk) => {
      process.stdout.write(chunk)
      output += chunk
      if (!setupReady(output)) return
      clearTimeout(timer)
      resolve({ env: setupEnv(output), stop })
    })
    exited.then((code) => {
      clearTimeout(timer)
      reject(new Error(`${script} ended (${code}) before it was ready.`))
    })
  })
}

/**
 * Takes the Mac's Maestro lock (docs/guides/test-stack.md#phones-maestro); a stale one is taken over: its worktree gone,
 * or the runner its `pid` names gone (a run killed by `timeout` never reaches its `finally`), or, with no `pid`, over an
 * hour old. Returns its release, which removes the lock only while it is still this run's.
 */
function lock() {
  const tmp = process.platform === 'darwin' ? '/private/tmp' : '/tmp'
  const dir = `${tmp}/claude-${userInfo().uid}/maestro.lock`
  mkdirSync(resolve(dir, '..'), { recursive: true })
  if (existsSync(dir)) {
    const owner = existsSync(join(dir, 'owner')) ? readFileSync(join(dir, 'owner'), 'utf8').trim() : ''
    const pid = existsSync(join(dir, 'pid')) ? Number(readFileSync(join(dir, 'pid'), 'utf8')) : 0
    const alive = pid > 0 ? running(pid) : Date.now() - statSync(dir).mtimeMs <= 3_600_000
    const stale = (owner && !existsSync(owner)) || !alive
    if (!stale) throw new Error(`Another Maestro run holds ${dir} (${owner || 'no owner'}): wait for it.`)
    rmSync(dir, { recursive: true, force: true })
  }
  mkdirSync(dir)
  writeFileSync(join(dir, 'owner'), root)
  writeFileSync(join(dir, 'pid'), String(process.pid))
  const pidFile = join(dir, 'pid')
  return () => {
    if (existsSync(pidFile) && readFileSync(pidFile, 'utf8') === String(process.pid)) rmSync(dir, { recursive: true, force: true })
  }
}

// One JVM home per attempt also isolates Library/Logs/maestro, adb keys and session state.
function runAndroid(command, dir, signal) {
  console.log(`Android outputs: ${dir}`)
  const env = { ...process.env, MAESTRO_OPTS: `${process.env.MAESTRO_OPTS ?? ''} -Duser.home="${dir}"` }
  return new Promise((done, reject) => {
    const child = spawn('maestro', command, { env, stdio: 'inherit' })
    const stop = () => child.kill('SIGTERM')
    signal.addEventListener('abort', stop, { once: true })
    let failure
    child.once('error', (error) => { failure = error })
    child.once('close', (code) => {
      signal.removeEventListener('abort', stop)
      if (failure) reject(failure)
      else done(code === 0)
    })
  })
}

export function androidPair(boxes, flows) {
  if (boxes.length !== 2 || flows.length < 2) throw new Error('Choose two Android sandboxes and at least two flows.')
  if (flows.some((f) => f.alone || f.setup)) throw new Error('Run flows marked alone or setup separately.')
  for (const key of ['name', 'port', 'token', 'serial']) {
    if (!boxes.every((box) => box[key]) || boxes[0][key] === boxes[1][key]) throw new Error(`Missing or shared sandbox ${key}.`)
  }
  return boxes.map((box, i) => ({ box, ids: [box.serial], flows: narrow(flows, { shard: `${i + 1}/2` }) }))
}

async function runPair(values, flows) {
  if (values.devices || values.results || values.ci || process.env.CI || process.platform !== 'darwin' ||
      process.arch !== 'arm64' || output('maestro', ['--version'])?.trim().split('\n').at(-1) !== '2.13.0') {
    throw new Error('--android-sandboxes requires local Apple Silicon Maestro 2.13.0 without --devices or --results.')
  }
  const pair = androidPair(values['android-sandboxes'].split(',').map((name) => ({
    ...sandbox(name, true), serial: serialOf(avdName(name)),
  })), flows)
  for (const { box } of pair) {
    const response = await fetch(`http://127.0.0.1:${box.port}/api/hello`, {
      method: 'POST', redirect: 'error', signal: AbortSignal.timeout(10000),
      headers: { Authorization: `Bearer ${box.token}`, 'Content-Type': 'application/json' }, body: '{}',
    })
    await response.body?.cancel()
    if (!response.ok) throw new Error(`${box.name} hello failed (${response.status}).`)
  }
  // Keep the lock through cancellation and any slower sibling, even if one spawn fails.
  const controller = new AbortController()
  const cancel = () => controller.abort()
  const signals = ['SIGINT', 'SIGTERM', 'SIGHUP']
  for (const signal of signals) process.on(signal, cancel)
  try {
    const settled = await Promise.allSettled(pair.map(async ({ box, ids, flows }, i) => {
      const dir = values['dry-run'] ? null : mkdtempSync(join(box.home, 'maestro-'))
      await runFlows(values, flows, box, ids, { dir, port: 27351 + i, name: box.name, serial: box.serial, signal: controller.signal })
    }))
    controller.signal.throwIfAborted()
    const failures = settled.filter((result) => result.status === 'rejected')
    if (failures.length) throw new Error(failures.map((result) => result.reason.message).join('\n'))
  } finally {
    for (const signal of signals) process.off(signal, cancel)
  }
}

async function main() {
  const text = { type: 'string' }
  const flag = { type: 'boolean' }
  const { values } = parseArgs({ options: { 'android-sandboxes': text, tags: text, flows: text, devices: text, state: text, shard: text, retries: text, repeat: text, results: text, 'not-run': text, all: flag, ci: flag, 'dry-run': flag } })
  const list = (value) => (value ?? '').split(',').map((t) => t.trim()).filter(Boolean)
  const tags = list(values.tags)
  const files = list(values.flows)
  if (!tags.length && !files.length && !values.all) throw new Error('Usage: node tools/maestro-run.mjs --tags smoke,<area>[,…] | --flows <file>.yaml[,…] | --all [--devices "<udid>,<serial>"] [--dry-run]')
  const named = flowsWith(tags, files, values.all)
  const missing = files.filter((file) => !named.some((flow) => flow.file === file))
  if (missing.length) throw new Error(`No flow ${missing.join(', ')} in apps/maestro.`)
  if (!named.length) throw new Error(`No flow carries ${tags.join(', ')}.`)
  const flows = narrow(named, values)
  if (!flows.length) return console.log('No flow left to run here.')
  // What couldn't run (CI's pairing failed): each flow gets its line in the results, so the summary names it.
  if (values['not-run']) {
    console.error(`\n== Not run (${values['not-run']}): ${flows.map((f) => f.file).join(', ')}`)
    if (values.results) appendFileSync(values.results, flows.map((f) => `${JSON.stringify({ flow: f.file, ok: false, notRun: values['not-run'], attempt: 0 })}\n`).join(''))
    process.exit(1)
  }
  const release = values['dry-run'] ? () => {} : lock()
  try {
    if (values['android-sandboxes'] !== undefined) return await runPair(values, flows)
    const box = sandbox()
    const ids = values.devices ? values.devices.split(',') : devices(box.name)
    if (!ids.length) throw new Error(process.platform === 'darwin' ? `No booted simulator "Codync ${box.name}": boot it first (docs/guides/dev-app.md#worktree-sandboxes).` : `No running emulator "${avdName(box.name)}": \`node tools/android-emulator.mjs start ${box.name}\` boots it (docs/guides/dev-app.md#worktree-sandboxes).`)
    await runFlows(values, flows, box, ids)
  } finally {
    release()
  }
}

async function runFlows(values, flows, box, ids, lane) {
  const retries = retryCount(values.retries)
  const runs = repeated(planRuns(flows), values.repeat)
  if (!values['dry-run']) answerLinks(ids)
  let failed = 0
  for (const [i, run] of runs.entries()) {
    // A setup that fails fails its run only: the runs after it still go.
    const setup = run.setup && !values['dry-run'] ? await startSetup(run.setup, box).catch((error) => error) : null
    if (setup instanceof Error) {
      console.error(`\n== Maestro run ${i + 1}/${runs.length}: ${run.flows.map((f) => f.file).join(', ')} not run: ${setup.message}`)
      failed += 1
      continue
    }
    const env = { HOST_PORT: String(box.port), HOST_TOKEN: box.token, ...run.env, ...setup?.env }
    for (const flow of run.flows) for (const [k, v] of Object.entries(flow.env)) if (v === null && process.env[k]) env[k] = process.env[k]
    const files = run.flows.map((f) => join(flowsDir, f.file))
    const envArgs = Object.entries(env).flatMap(([k, v]) => ['-e', `${k}=${v}`])
    // A run alone goes to each phone in turn; the others shard across all of them in one Maestro process.
    const commands = run.alone ? ids.map((id) => ['--device', id, 'test', ...envArgs])
      : [['--device', ids.join(','), 'test', '--shard-all', String(ids.length), ...envArgs]]
    const note = run.clearsState ? ' (clears the apps\' state: last)' : run.alone ? ' (alone: one phone at a time)' : run.setup ? ` (after ${run.setup})` : ''
    console.log(`\n== Maestro run ${i + 1}/${runs.length}${note}: ${run.flows.map((f) => f.file).join(', ')}`)
    const motionBack = run.clearsState && !values['dry-run'] ? stillWelcome(ids) : () => {}
    try {
      for (const args of commands) {
        console.log(`maestro ${[...args, ...files].map((a) => (a.startsWith('HOST_TOKEN=') ? 'HOST_TOKEN=…' : a)).join(' ')}`)
        if (values['dry-run']) continue
        if (run.clearsState) resetKeychains(ids)
        if (!await maestro(args, files, retries, values.results, lane)) failed += 1
      }
    } finally {
      motionBack()
      await setup?.stop()
    }
  }
  if (failed) throw new Error(`${box.name}: ${failed} Maestro run(s) failed.`)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exit(1)
  })
}
