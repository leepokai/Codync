#!/usr/bin/env node
// Runs the Maestro flows of some tags on a sandbox's phones, set up the way the flows need
// (docs/guides/test-stack/maestro.md):
//
//   node tools/maestro-run.mjs --tags smoke,tasks [--phones ios,android | --devices "<udid>,<serial>"] [--dry-run]
//   node tools/maestro-run.mjs --flows tasks.yaml,new-session.yaml   (those flows only, set up the same way)
//   (--name <sandbox>: on that sandbox of this worktree; by default the one named after the worktree's folder;
//   --minutes <n>: stop that long after the run got its phones, however long it waited for them)
//   CI (.github/workflows/android-e2e.yml, whose shards name their --flows) and longer runs add: --all (every flow),
//   --ci (leave out the flows whose header says `# maestro-run: not in CI`), --state clearing|keeping (only the flows
//   that do or don't clear the app's state),
//   --shard 2/6 (every sixth flow, from the second), --retries 1 (run the flows that failed once more),
//   --repeat 3 (every flow that many times, for a burn-in: docs/guides/test-stack/ci-jobs.md#burn-in),
//   --results <file> (append each flow's outcome and seconds per attempt, a JSON line, for tools/ci-e2e-summary.mjs and
//   maestro-times.mjs) and
//   --not-run <why> (run nothing: note each flow as not run, and why, in the results, and exit 1).
//
// - Start as many of these as you like: each waits for its turn (work-queue.mjs) while another run is on its phones
//   or its sandbox's host, or as many phones run flows as this computer carries.
// - Each phone gets a Maestro process of its own, with its own home folder (sessions, driver files) and output folder in
//   ~/.maestro/tests, and on a simulator or emulator its own driver port, so phones side by side share nothing. It is the Maestro
//   tools/maestro.json names.
// - Every flow gets the sandbox's HOST_PORT and HOST_TOKEN, and the stand-in agents its header names
//   (`# maestro-run: -e TASK_AGENT="$PWD/host/tests/fixtures/work_agent.py"`): one Maestro `-e` holds one value for every
//   flow of a run, so flows naming the same variable for different scripts (FIXTURE_AGENT) go in runs of their own.
// - Flows that clear the app's state (`clearState: true`: welcome, continue-without-account, sign-in-cancel, …) sign the
//   phone out and unpair it, which every other flow needs: they run last, in a run of their own.
// - Flows whose header says `# maestro-run: alone` (they read state of the host's that the other phone's flows change,
//   such as Claude Code's usage) run on one phone at a time, with nothing beside them, after the shared runs. With one
//   phone there is no other, so they end the shared run: a run of their own costs a minute of Maestro starting.
// - A flow whose header names a setup script (`# maestro-run: setup chain-continue-setup.mjs`, beside the flow) gets a
//   run of its own: the script starts first with the sandbox's port, token and data folder, prints `ready` or the `-e KEY=value`
//   line the flow needs, stays up through the run and is stopped (SIGTERM, which cleans up after it) once the run ends.
//   A retry gets a new one, so it finds nothing of the attempt before it (a switch that one turned on, its messages).
//   On a sandbox it can't set up it prints `not here: <why>` instead: the flow is left out with that reason, but in CI,
//   and when nothing else ran, that fails the run.
// - Flows whose header asks for a value only a person can give (`-e BOAT_KEY=<…>`) run without it unless it is in the
//   environment.
// - The sandbox must be one started with `--cdp`, whose host gives no message to an agent installed on this computer; a
//   run in which it refused one fails, whatever its flows say (maestro-real-agents.mjs).
//
// Exits non-zero when a run fails; prints each run's command first.
import { spawn } from 'node:child_process'
import { appendFileSync, existsSync, readFileSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { sandboxName } from '../apps/desktop/src/shared/dev-sandbox.ts'
import { flowsDir, flowsWith, narrow, planRuns, repeated } from './maestro-flows.mjs'
import { maestroBin } from './maestro-install.mjs'
import { answerSystem, bootAgain, closeAfterWalk, mustStillRun, openPhones, phoneOf, reach, readyToClear, sandboxPhones } from './maestro-phones.mjs'
import { endLeftover, GOODBYE, outputFolder, runMaestro } from './maestro-process.mjs'
import { watchRefusals } from './maestro-real-agents.mjs'
import { takeTurn } from './work-queue.mjs'
import { usualPhone } from './sandbox-phones.mjs'

const root = resolve(import.meta.dirname, '..')
const USAGE = 'Usage: node tools/maestro-run.mjs --tags smoke,<area>[,…] | --flows <file>.yaml[,…] | --all [--name <sandbox>] [--phones ios,android | --devices "<udid>,<serial>"] [--minutes <n>] [--dry-run]'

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

/** How long each flow took, in seconds, as a Maestro JUnit report says: name → seconds. */
function flowSeconds(report) {
  return new Map([...(report ?? '').matchAll(/<testcase [^>]*>/g)].map(([tag]) => [tag.match(/\bname="([^"]*)"/)?.[1], Number(tag.match(/\btime="([\d.]+)"/)?.[1])]))
}

/**
 * Each of `files`' outcome in one attempt, from its Maestro JUnit report (null when Maestro wrote none) and whether
 * the attempt `passed`, with the `seconds` it took where the report says so.
 */
export function outcomes(files, report, passed) {
  const failed = report === null ? [] : failedFlows(report)
  const took = flowSeconds(report)
  const named = files.map((file) => {
    const ok = !failed.some((name) => basename(name, '.yaml') === basename(file, '.yaml'))
    const seconds = took.get(basename(file, '.yaml'))
    return { flow: basename(file), ok, ...(seconds ? { seconds } : {}) }
  })
  // A failed attempt whose report names none of them (no report, or Maestro died first) failed them all.
  if (passed || named.some((o) => !o.ok)) return named
  return named.map(({ flow }) => ({ flow, ok: false, unreported: true }))
}

/** How often Maestro may start without getting to the phone: no flow ran, so none of them failed. */
const STARTS = 3

const shown = (args) => `maestro ${args.map((a) => (a.startsWith('HOST_TOKEN=') ? 'HOST_TOKEN=…' : a)).join(' ')}`

/**
 * One Maestro on a phone for `files`. Resolves to whether they all `passed`, whether it got to the phone (`up`), and its
 * JUnit `report` (null when it wrote none).
 */
async function maestroOn({ phone, lane, mark }, files, envArgs, { sandbox, bin, signal, refusals }) {
  signal.throwIfAborted()
  mustStillRun(phone)
  const options = await reach(phone, lane, signal)
  await endLeftover(phone.id)
  await answerSystem(phone)
  const output = outputFolder(sandbox, phone)
  const report = join(output, 'report.xml')
  const args = ['--device', phone.id, ...options, 'test', '--debug-output', output, '--flatten-debug-output', '--format', 'junit', '--output', report, ...envArgs, ...files]
  console.log(`${mark}${shown(args)}`)
  const { passed, up } = await runMaestro(bin, args, mark, signal, refusals.heard)
  // A stopped run's flows neither passed nor failed.
  signal.throwIfAborted()
  if (!passed) {
    console.log(`${mark}Maestro's log, report and screenshots: ${output}`)
    await endLeftover(phone.id)
  }
  const text = existsSync(report) ? readFileSync(report, 'utf8') : null
  return { passed, up: up || text !== null, report: text }
}

/**
 * Runs `files` on one phone, once: its `attempt`, with `left` more to come if it fails. Appends the outcomes to `results`
 * when given. Resolves to the `files` that failed (the JUnit report names them; without one, all of them) and whether the
 * phone has to `reboot` before it runs more.
 */
async function drive(seat, files, envArgs, options) {
  const { attempt, left, results } = options
  let ended = await maestroOn(seat, files, envArgs, options)
  // No flow ran, so that was none of their tries. The phone isn't booted again for it: a simulator that had only just
  // booted is what kept the driver from coming up (CI, 2026-12-22).
  for (let start = 2; !ended.up && start <= STARTS; start += 1) {
    console.log(`\n${seat.mark}== Maestro never got to the phone: starting it again (${start} of ${STARTS})`)
    ended = await maestroOn(seat, files, envArgs, options)
  }
  const { passed, report } = ended
  const reached = outcomes(files, report, passed)
  if (results) appendFileSync(results, reached.map((o) => `${JSON.stringify({ ...o, attempt })}\n`).join(''))
  if (passed) return { files: [], reboot: false }
  // The driver is gone: no report (it never came up, as after an app crash on CI: "iOS driver not ready in time" on
  // every run after it, pairing included) or one saying so. A fresh boot gives the next attempt or run a working one.
  return { files: files.filter((_, i) => !reached[i].ok), reboot: needsReboot(left, reached, report) }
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

/** Why a setup script can't set its flow up on this sandbox (its whole `not here: <why>` line), or null. */
export function setupNotHere(output) {
  return output.match(/^not here: (.+?)\r?\n/m)?.[1] ?? null
}

/** A flow's setup script never got it ready. */
class SetupFailed extends Error {}
/** A flow left out: its setup script can't set it up on this sandbox. */
class NotHere extends Error {}

/**
 * Starts a flow's setup script (apps/maestro/<script> <port> <token> <sandbox data folder>) and waits up to 3 minutes for its `ready` or
 * `-e` line.
 * Resolves to the variables it printed and its stop, which ends it with SIGTERM and waits for its cleanup. `mayLeaveOut`:
 * one that can't set the flow up here leaves it out (NotHere) instead of failing.
 */
function startSetup(script, box, signal, mayLeaveOut) {
  signal.throwIfAborted()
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
    const timer = setTimeout(() => giveUp(new SetupFailed(`${script} printed no ready or -e line in 3 minutes.`)), 180_000)
    const waited = () => {
      clearTimeout(timer)
      signal.removeEventListener('abort', stopped)
    }
    child.stdout.on('data', (chunk) => {
      process.stdout.write(chunk)
      output += chunk
      const why = setupNotHere(output)
      if (why) giveUp(mayLeaveOut ? new NotHere(why) : new SetupFailed(why))
      if (!setupReady(output)) return
      waited()
      resolve({ env: setupEnv(output), stop })
    })
    exited.then((code) => {
      waited()
      // One that giveUp stopped has its reason from there.
      if (!child.killed) reject(new SetupFailed(`${script} ended (${code}) before it was ready.`))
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

/**
 * One attempt at a run: each of `jobs` is a phone with the files it still has to pass, side by side, or one after the other
 * for a run alone. Resolves to what `drive` says of each phone, without those that can't go on.
 */
async function attemptOnPhones(run, jobs, args, options) {
  const one = async ({ seat, files }) => {
    // Once for all its attempts: `runOnPhones` undoes it after the last.
    if (run.clearsState && options.attempt === 1) options.undos.push(await readyToClear(seat.phone))
    return { seat, ...await drive(seat, files, args, options) }
  }
  const results = []
  // Every phone ends before the attempt does, also when one can't go on.
  if (run.alone) for (const job of jobs) results.push(...await Promise.allSettled([one(job)]))
  else results.push(...await Promise.allSettled(jobs.map(one)))
  options.signal.throwIfAborted()
  for (const { reason } of results) if (reason) console.error(reason.message)
  return results.flatMap(({ value }) => value ?? [])
}

/** One run, and what failed once more per retry. Resolves to how many phones failed it in the end. */
async function runWithRetries(run, seats, title, box, options) {
  let jobs = seats.map((seat) => ({ seat, files: filesOf(run) }))
  let lost = 0
  for (let attempt = 1, left = options.retries; ; attempt += 1, left -= 1) {
    // One of its own for each attempt: a retry on the setup the first attempt used starts from what that one left there.
    // CI's host is made for every flow CI runs, and a flow that failed once was here: neither is left out.
    const setup = run.setup ? await startSetup(run.setup, box, options.signal, !options.ci && attempt === 1) : null
    if (attempt === 1) console.log(`\n== ${title}`)
    const ended = await attemptOnPhones(run, jobs, envArgs(run, box, setup?.env), { ...options, attempt, left }).finally(() => setup?.stop())
    // Not before the setup has ended: the app, still open, hears that its bots are gone. One that starts with them on its
    // list has two of each name for a moment, and the flow opens the wrong one.
    await Promise.all(ended.map(({ seat, reboot }) => reboot && bootAgain(seat.phone)))
    lost += jobs.length - ended.length
    jobs = ended.filter(({ files }) => files.length)
    if (!jobs.length || !left) return lost + jobs.length
    for (const { seat, files } of jobs) console.log(`\n${seat.mark}== Retrying ${files.map((f) => basename(f)).join(', ')}`)
  }
}

/**
 * One run with its retries, and then each phone it readied put back. Not between two attempts: a simulator that stopped
 * answering takes no setting until it has booted again. Resolves to how many phones failed it, at least one when a phone
 * can't be put back.
 */
async function runOnPhones(run, seats, title, box, options) {
  const undos = []
  let failed = 0
  try {
    failed = await runWithRetries(run, seats, title, box, { ...options, undos })
  } finally {
    for (const { reason } of await Promise.allSettled(undos.map((undo) => undo()))) {
      if (!reason) continue
      console.error(reason.message)
      failed ||= 1
    }
  }
  return failed
}

async function runFlows(runs, seats, box, options) {
  let failed = 0
  let leftOut = 0
  for (const [i, run] of runs.entries()) {
    options.signal.throwIfAborted()
    const title = heading(run, i, runs.length)
    try {
      const phonesFailed = await runOnPhones(run, seats, title, box, options)
      // It fails its run only, as a flow does, and once however many phones failed it too.
      const refused = options.refusals.ofRun(run.flows.map((f) => f.file))
      if (refused) console.error(refused)
      failed += refused ? Math.max(phonesFailed, 1) : phonesFailed
    } catch (error) {
      if (error instanceof NotHere) {
        console.log(`\n== ${title} left out: ${error.message}`)
        leftOut += 1
      } else if (error instanceof SetupFailed) {
        // It fails its run only: the runs after it still go.
        console.error(`\n== ${title} not run: ${error.message}`)
        failed += 1
      } else throw error
    }
  }
  if (failed) throw new Error(`${failed} Maestro run(s) failed.`)
  if (leftOut === runs.length) throw new Error('No flow ran.')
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
  const box = sandbox(values.name)
  const phones = values.devices ? list(values.devices).map(phoneOf) : sandboxPhones(box.name, list(values.phones ?? usualPhone))
  if (!phones.length) throw new Error('No phone to run on: --phones and --devices take at least one.')
  const runs = repeated(planRuns(flows, phones.length), values.repeat)
  if (values['dry-run']) {
    for (const [i, run] of runs.entries()) {
      console.log(`\n== ${heading(run, i, runs.length)}`)
      for (const { id } of phones) console.log(shown(['--device', id, 'test', ...envArgs(run, box), ...filesOf(run)]))
    }
    return
  }
  // Before its turn too: a sandbox it can't run on says so at once.
  watchRefusals(box.home)
  // Before its turn: a download holds nobody up.
  const bin = await maestroBin()
  const stop = stopSignal()
  const turn = await takeTurn({ sandbox: box.name, phones: phones.map((p) => p.id), label: `${box.name} (${phones.map((p) => p.kind).join(', ')})` }, { signal: stop.signal })
  // sleep-ok: the run's own time limit, cleared when it ends.
  const timer = minutes && setTimeout(() => stop.abort(new Error(`Stopped: its ${minutes} minutes are up.`)), minutes * 60_000)
  try {
    await openPhones(phones)
    const seats = phones.map((phone, i) => ({ phone, lane: turn.lanes[i], mark: phones.length > 1 ? `[${phone.kind} ${phone.id.slice(0, 13)}] ` : '' }))
    await runFlows(runs, seats, box, { sandbox: box.name, bin, retries, results: values.results, ci: values.ci, signal: stop.signal, refusals: watchRefusals(box.home) })
  } finally {
    clearTimeout(timer)
    await closeAfterWalk(phones).catch((error) => console.error(error.message))
    turn.leave()
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exit(1)
  })
}
