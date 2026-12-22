#!/usr/bin/env node
// Runs the Maestro flows of some tags on a sandbox's phones, set up the way the flows need
// (docs/guides/test-stack.md#phones-maestro):
//
//   node tools/maestro-run.mjs --tags smoke,tasks [--phones ios,android | --devices "<udid>,<serial>"] [--dry-run]
//   node tools/maestro-run.mjs --flows tasks.yaml,new-session.yaml   (those flows only, set up the same way)
//   (--name <sandbox>: on that sandbox of this worktree; by default the one named after the worktree's folder;
//   --minutes <n>: stop that long after the run got its phones, however long it waited for them)
//   CI (.github/workflows/android-e2e.yml) adds: --all (every flow), --ci (leave out the flows whose header says
//   `# maestro-run: not in CI`), --state clearing|keeping (only the flows that do or don't clear the app's state),
//   --shard 2/6 (every sixth flow, from the second), --retries 1 (run the flows that failed once more),
//   --repeat 3 (every flow that many times, for a burn-in: docs/guides/test-stack.md#burn-in),
//   --results <file> (append each flow's outcome per attempt, a JSON line, for tools/ci-e2e-summary.mjs) and
//   --not-run <why> (run nothing: note each flow as not run, and why, in the results, and exit 1).
//
// - Start as many of these as you like: each waits for its turn (maestro-queue.mjs) while another run is on its phones
//   or its sandbox's host, or as many phones run flows as this computer carries.
// - Each phone gets a Maestro process of its own, with its own port, home folder (sessions, driver files) and output
//   folder in ~/.maestro/tests, so phones side by side share nothing. It is the Maestro tools/maestro.json names.
// - Every flow gets the sandbox's HOST_PORT and HOST_TOKEN, and the stand-in agents its header names
//   (`-e TASK_AGENT="$PWD/host/tests/fixtures/work_agent.py"`): one Maestro `-e` holds one value for every flow of a
//   run, so flows naming the same variable for different scripts (FIXTURE_AGENT) go in runs of their own.
// - Flows that clear the app's state (`clearState: true`: welcome, continue-without-account, sign-in-cancel, …) sign the
//   phone out and unpair it, which every other flow needs: they run last, in a run of their own.
// - Flows whose header says `# maestro-run: alone` (they read state of the host's that the other phone's flows change,
//   such as Claude Code's usage) run on one phone at a time, with nothing beside them, after the shared runs.
// - A flow whose header names a setup script (`# maestro-run: setup chain-continue-setup.mjs`, beside the flow) gets a
//   run of its own: the script starts first with the sandbox's port, token and data folder, prints `ready` or the `-e KEY=value`
//   line the flow needs, stays up through the run and is stopped (SIGTERM, which cleans up after it) once the run ends.
// - Flows whose header asks for a value only a person can give (`-e LOGIN_PROFILE=<…>`) run without it
//   (they sit out, as their header says) unless it is in the environment.
//
// Exits non-zero when a run fails; prints each run's command first.
import { spawn } from 'node:child_process'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { sandboxName } from '../apps/desktop/src/shared/dev-sandbox.ts'
import { flowsDir, flowsWith, narrow, planRuns, repeated } from './maestro-flows.mjs'
import { maestroBin } from './maestro-install.mjs'
import { bootAgain, mustStillRun, phoneOf, reach, readyToClear, sandboxPhones } from './maestro-phones.mjs'
import { takeTurn } from './maestro-queue.mjs'
import { coveredPhone } from './sandbox-phones.mjs'

const root = resolve(import.meta.dirname, '..')
const USAGE = 'Usage: node tools/maestro-run.mjs --tags smoke,<area>[,…] | --flows <file>.yaml[,…] | --all [--name <sandbox>] [--phones ios,android | --devices "<udid>,<serial>"] [--minutes <n>] [--dry-run]'
/** How long a stopped Maestro may take to put its phone in order before it is killed. */
const GOODBYE = 30_000

/** The names of the flows a Maestro JUnit report marks as failed. */
export function failedFlows(report) {
  return report.split('<testcase ').slice(1).filter((testcase) => testcase.split('</testcase>')[0].includes('<failure'))
    .map((testcase) => testcase.match(/\bname="([^"]*)"/)?.[1]).filter(Boolean)
}

/**
 * What a Maestro JUnit report says once the iPhone's driver, or the simulator under it, no longer answers: every flow
 * after it fails the same way until the simulator is booted again. The last one is simctl's, for an app it can't launch.
 */
const DRIVER_GONE = /became unreachable|Transport unreachable|driver not ready in time|An error was encountered processing the command/
export const driverLost = (report) => DRIVER_GONE.test(report ?? '')

/** Whether the phone starts afresh after a failed attempt: always before a retry (the driver can die after its
 * last flow without the report saying so), else when the report shows it gone. */
export function needsReboot(left, reached, report) {
  return left > 0 || reached.every((o) => o.unreported) || driverLost(report)
}

/** `--retries` as a count: a whole number from 0, else an error (the retry loop stops only at exactly 0). */
export function retryCount(value = '0') {
  if (!/^\d+$/.test(value)) throw new Error(`--retries is a whole number from 0, not ${value}.`)
  return Number(value)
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
 * A home folder for one Maestro process. Two that share one lose each other's driver: Maestro notes the phones it
 * drives there and doesn't open a second driver beside one it finds, and it writes its own tools there at every start.
 * The adb key an emulator trusts and the crash reports stay this computer's.
 */
function maestroHome() {
  const home = mkdtempSync(join(tmpdir(), 'codync-e2e-maestro-'))
  for (const kept of ['.android/adbkey', '.android/adbkey.pub', 'Library/Logs/DiagnosticReports']) {
    if (!existsSync(join(homedir(), kept))) continue
    mkdirSync(dirname(join(home, kept)), { recursive: true })
    symlinkSync(join(homedir(), kept), join(home, kept))
  }
  return home
}

const environment = (home) => ({
  // Five minutes: Maestro's own limits (15 s on Android, two minutes on the iPhone) run out on a busy computer, as CI's
  // are just after a simulator boots ("iOS driver not ready in time").
  MAESTRO_DRIVER_STARTUP_TIMEOUT: '300000',
  ...process.env,
  MAESTRO_OPTS: `${process.env.MAESTRO_OPTS ?? ''} -Duser.home="${home}"`,
  // A new home folder looks like a first run each time: no usage data, update check or advertisements.
  MAESTRO_CLI_NO_ANALYTICS: '1', MAESTRO_DISABLE_UPDATE_CHECK: 'true', MDEV_CI: 'codync',
})

/**
 * Runs `maestro <args>` to its end, its lines starting with `mark`; resolves to whether everything passed. `signal`
 * stops it with SIGTERM, on which it takes its driver off the phone.
 */
function runMaestro(bin, args, mark, signal) {
  const home = maestroHome()
  return new Promise((done, reject) => {
    const child = spawn(bin, args, { env: environment(home), stdio: ['ignore', 'pipe', 'pipe'] })
    for (const out of ['stdout', 'stderr']) createInterface({ input: child[out] }).on('line', (line) => process[out].write(`${mark}${line}\n`))
    let killer
    const stop = () => {
      child.kill('SIGTERM')
      // sleep-ok: the cap on its clean end; the close event clears it.
      killer = setTimeout(() => child.kill('SIGKILL'), GOODBYE)
    }
    signal.addEventListener('abort', stop, { once: true })
    child.once('error', reject)
    child.once('close', (code) => done(code === 0))
    child.once('close', () => {
      clearTimeout(killer)
      signal.removeEventListener('abort', stop)
    })
  }).finally(() => rmSync(home, { recursive: true, force: true }))
}

/** A folder of its own for one Maestro process's log, screenshots and report. */
function outputFolder(sandbox, { kind }) {
  const tests = join(homedir(), '.maestro/tests')
  mkdirSync(tests, { recursive: true })
  const now = new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString()
  return mkdtempSync(join(tests, `${now.slice(0, 10)}_${now.slice(11, 19).replaceAll(':', '')}-${sandbox}-${kind}-`))
}

const shown = (args) => `maestro ${args.map((a) => (a.startsWith('HOST_TOKEN=') ? 'HOST_TOKEN=…' : a)).join(' ')}`

/**
 * Runs `files` on one phone, and what failed once more per retry (the JUnit report names it; without one, all of them).
 * Appends each attempt's outcomes to `results` when given. Resolves to whether everything passed in the end.
 */
async function drive({ phone, lane, mark }, files, envArgs, { sandbox, bin, retries, results, signal }) {
  for (let attempt = 1, left = retries; ; attempt += 1, left -= 1) {
    signal.throwIfAborted()
    mustStillRun(phone)
    const output = outputFolder(sandbox, phone)
    const report = join(output, 'report.xml')
    const args = [...await reach(phone, lane), 'test', '--debug-output', output, '--flatten-debug-output', '--format', 'junit', '--output', report, ...envArgs, ...files]
    console.log(`${mark}${shown(args)}`)
    const passed = await runMaestro(bin, args, mark, signal)
    // A stopped run's flows neither passed nor failed.
    signal.throwIfAborted()
    const text = existsSync(report) ? readFileSync(report, 'utf8') : null
    const reached = outcomes(files, text, passed)
    if (results) appendFileSync(results, reached.map((o) => `${JSON.stringify({ ...o, attempt })}\n`).join(''))
    if (passed) return true
    console.log(`${mark}Maestro's log, report and screenshots: ${output}`)
    // The driver is gone: no report (it never came up, as after an app crash on CI: "iOS driver not ready in time" on
    // every run after it, pairing included) or one saying so. A fresh boot gives the next attempt or run a working one.
    if (needsReboot(left, reached, text)) await bootAgain(phone)
    if (!left) return false
    const failed = text ? failedFlows(text) : []
    const again = files.filter((file) => failed.some((name) => basename(name, '.yaml') === basename(file, '.yaml')))
    if (again.length) files = again
    console.log(`\n${mark}== Retrying ${files.map((f) => basename(f)).join(', ')}`)
  }
}

/** A sandbox of this worktree, by default the one named after its folder: its port and token (`npm run dev` in apps/desktop made it). */
function sandbox(name = sandboxName(basename(root))) {
  if (!/^[A-Za-z0-9._-]+$/.test(name)) throw new Error('Invalid sandbox name.')
  const home = join(homedir(), `.codync-dev-${name}`)
  const file = join(home, 'sandbox.json')
  if (!existsSync(file)) throw new Error(`No sandbox at ${home}: start it with \`npm run dev -- --cdp\` in apps/desktop.`)
  const { port, worktree } = JSON.parse(readFileSync(file, 'utf8'))
  if (worktree !== root) throw new Error(`The sandbox ${name} belongs to ${worktree}: name one of this worktree's with --name <name>.`)
  return { name, port, home, token: readFileSync(join(home, 'token'), 'utf8').trim() }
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
function startSetup(script, box, signal) {
  const child = spawn(process.execPath, [join(flowsDir, script), String(box.port), box.token, box.home], { stdio: ['ignore', 'pipe', 'inherit'] })
  const exited = new Promise((done) => child.once('exit', done))
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM')
    // sleep-ok: the cap on waiting for the exit event, which resolves the race at once.
    await Promise.race([exited, new Promise((done) => setTimeout(done, GOODBYE).unref())])
  }
  return new Promise((resolve, reject) => {
    let output = ''
    const giveUp = (why) => stop().then(() => reject(why))
    const stopped = () => giveUp(signal.reason)
    signal.addEventListener('abort', stopped, { once: true })
    // sleep-ok: the deadline for the ready line, cleared the moment it arrives.
    const timer = setTimeout(() => giveUp(new Error(`${script} printed no ready or -e line in 3 minutes.`)), 180_000)
    const waited = () => {
      clearTimeout(timer)
      signal.removeEventListener('abort', stopped)
    }
    child.stdout.on('data', (chunk) => {
      process.stdout.write(chunk)
      output += chunk
      if (!setupReady(output)) return
      waited()
      resolve({ env: setupEnv(output), stop })
    })
    exited.then((code) => {
      waited()
      reject(new Error(`${script} ended (${code}) before it was ready.`))
    })
  })
}

/** The `-e` options of one run's flows: the sandbox's host, what their headers name, and what `extra` adds. */
function envArgs(run, box, extra) {
  const env = { HOST_PORT: String(box.port), HOST_TOKEN: box.token, ...run.env, ...extra }
  for (const flow of run.flows) for (const [k, v] of Object.entries(flow.env)) if (v === null && process.env[k]) env[k] = process.env[k]
  return Object.entries(env).flatMap(([k, v]) => ['-e', `${k}=${v}`])
}

const filesOf = (run) => run.flows.map((f) => join(flowsDir, f.file))

function heading(run, i, count) {
  const note = run.clearsState ? ' (clears the apps\' state: last)' : run.alone ? ' (alone: one phone at a time)' : run.setup ? ` (after ${run.setup})` : ''
  return `Maestro run ${i + 1}/${count}${note}: ${run.flows.map((f) => f.file).join(', ')}`
}

/** One run on every phone: side by side, or one after the other for a run alone. Resolves to how many phones failed it. */
async function runOnPhones(run, seats, args, options) {
  const one = async (seat) => {
    const undo = run.clearsState ? await readyToClear(seat.phone) : () => {}
    try {
      return await drive(seat, filesOf(run), args, options)
    } finally {
      await undo()
    }
  }
  const results = []
  // Every phone ends before the run does, also when one can't go on.
  if (run.alone) for (const seat of seats) results.push(...await Promise.allSettled([one(seat)]))
  else results.push(...await Promise.allSettled(seats.map(one)))
  options.signal.throwIfAborted()
  for (const { reason } of results) if (reason) console.error(reason.message)
  return results.filter((result) => !result.value).length
}

async function runFlows(runs, seats, box, options) {
  let failed = 0
  for (const [i, run] of runs.entries()) {
    options.signal.throwIfAborted()
    // A setup that fails fails its run only: the runs after it still go.
    const setup = run.setup ? await startSetup(run.setup, box, options.signal).catch((error) => error) : null
    options.signal.throwIfAborted()
    if (setup instanceof Error) {
      console.error(`\n== ${heading(run, i, runs.length)} not run: ${setup.message}`)
      failed += 1
      continue
    }
    console.log(`\n== ${heading(run, i, runs.length)}`)
    try {
      failed += await runOnPhones(run, seats, envArgs(run, box, setup?.env), options)
    } finally {
      await setup?.stop()
    }
  }
  if (failed) throw new Error(`${failed} Maestro run(s) failed.`)
}

/** Aborts on what ends a process (Ctrl-C, `timeout`, a closed terminal), so the run puts its phones in order first. */
function stopSignal() {
  const controller = new AbortController()
  for (const name of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(name, () => controller.abort(new Error(`Stopped by ${name}.`)))
  return controller
}

/** `--minutes` as a number above 0; none without it. */
export function minuteLimit(value) {
  if (value !== undefined && !(Number(value) > 0)) throw new Error(`--minutes is a number above 0, not ${value}.`)
  return value === undefined ? null : Number(value)
}

async function main() {
  const text = { type: 'string' }
  const flag = { type: 'boolean' }
  const { values } = parseArgs({ options: { name: text, tags: text, flows: text, phones: text, devices: text, minutes: text, state: text, shard: text, retries: text, repeat: text, results: text, 'not-run': text, all: flag, ci: flag, 'dry-run': flag } })
  const list = (value) => (value ?? '').split(',').map((t) => t.trim()).filter(Boolean)
  const tags = list(values.tags)
  const files = list(values.flows)
  if (!tags.length && !files.length && !values.all) throw new Error(USAGE)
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
  const retries = retryCount(values.retries)
  const minutes = minuteLimit(values.minutes)
  const runs = repeated(planRuns(flows), values.repeat)
  const box = sandbox(values.name)
  // By default the phone this computer covers; CI covers the other (docs/guides/test-stack.md#minimal-e2e-by-the-computers-os).
  const phones = values.devices ? list(values.devices).map(phoneOf) : sandboxPhones(box.name, list(values.phones ?? coveredPhone))
  if (values['dry-run']) {
    for (const [i, run] of runs.entries()) {
      console.log(`\n== ${heading(run, i, runs.length)}`)
      for (const { id } of phones) console.log(shown(['--device', id, 'test', ...envArgs(run, box), ...filesOf(run)]))
    }
    return
  }
  // Before its turn: a download holds nobody up.
  const bin = await maestroBin()
  const stop = stopSignal()
  const turn = await takeTurn({ sandbox: box.name, phones: phones.map((p) => p.id), label: `${box.name} (${phones.map((p) => p.kind).join(', ')})` }, { signal: stop.signal })
  // sleep-ok: the run's own time limit, cleared when it ends.
  const timer = minutes && setTimeout(() => stop.abort(new Error(`Stopped: its ${minutes} minutes are up.`)), minutes * 60_000)
  try {
    const seats = phones.map((phone, i) => ({ phone, lane: turn.lanes[i], mark: phones.length > 1 ? `[${phone.kind} ${phone.id.slice(0, 13)}] ` : '' }))
    await runFlows(runs, seats, box, { sandbox: box.name, bin, retries, results: values.results, signal: stop.signal })
  } finally {
    clearTimeout(timer)
    turn.leave()
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exit(1)
  })
}
