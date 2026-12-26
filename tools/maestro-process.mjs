// One Maestro process of maestro-run.mjs (docs/guides/test-stack/maestro.md#several-runs-at-once): what it needs to share nothing
// with those beside it, its run to the end, and the end of one that a killed runner left behind.
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as pause } from 'node:timers/promises'
import { maestroCache } from './maestro-install.mjs'

/** How long a stopped process may take to put its phone in order before it is killed. */
export const GOODBYE = 30_000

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
  // Ten minutes: Maestro's own limits (15 s on Android, two minutes on the iPhone) run out on a busy computer ("iOS
  // driver not ready in time"). On CI's Mac just after a simulator's first boot the driver came up in 5 min 25 s.
  MAESTRO_DRIVER_STARTUP_TIMEOUT: '600000',
  ...process.env,
  MAESTRO_OPTS: `${process.env.MAESTRO_OPTS ?? ''} -Duser.home="${home}"`,
  // A new home folder looks like a first run each time: no usage data, update check or advertisements.
  MAESTRO_CLI_NO_ANALYTICS: '1', MAESTRO_DISABLE_UPDATE_CHECK: 'true', MDEV_CI: 'codync',
})

/**
 * What Maestro says when it never got to the phone, which is before any flow: the iPhone's driver, then Android's, then an
 * Android phone it didn't find, since another one began to boot or shut down just then (maestro-phones.mjs, `reach`).
 */
const NEVER_UP = /iOS driver not ready in time|Android driver did not start up in time|instrumentation could not be initialized|is not connected|No Android device found with id/

/**
 * Runs `maestro <args>` to its end, its lines starting with `mark`; resolves to whether everything `passed` and whether
 * its driver came `up` at all. `heard` gets each line. `signal` stops it with SIGTERM, on which it takes its driver off
 * the phone.
 */
export function runMaestro(bin, args, mark, signal, heard) {
  // Stopped while its phone was made ready: the abort event is over, so the listener below would never hear of it.
  signal.throwIfAborted()
  const home = maestroHome()
  return new Promise((done, reject) => {
    const child = spawn(bin, args, { env: environment(home), stdio: ['ignore', 'pipe', 'pipe'] })
    let up = true
    for (const out of ['stdout', 'stderr']) {
      createInterface({ input: child[out] }).on('line', (line) => {
        process[out].write(`${mark}${line}\n`)
        if (NEVER_UP.test(line)) up = false
        heard(line)
      })
    }
    let killer
    const stop = () => {
      child.kill('SIGTERM')
      // sleep-ok: the cap on its clean end; the close event clears it.
      killer = setTimeout(() => child.kill('SIGKILL'), GOODBYE)
    }
    signal.addEventListener('abort', stop, { once: true })
    child.once('error', reject)
    child.once('close', (code) => {
      clearTimeout(killer)
      signal.removeEventListener('abort', stop)
      done({ passed: code === 0, up })
    })
  }).finally(() => rmSync(home, { recursive: true, force: true }))
}

/** A folder of its own for one Maestro process's log, screenshots and report. */
export function outputFolder(sandbox, { kind }) {
  const tests = join(homedir(), '.maestro/tests')
  mkdirSync(tests, { recursive: true })
  const now = new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString()
  return mkdtempSync(join(tests, `${now.slice(0, 10)}_${now.slice(11, 19).replaceAll(':', '')}-${sandbox}-${kind}-`))
}

/**
 * The pids of what an earlier Maestro left on a phone (its `--device`), and of all they started: itself, from our own
 * folder, which only maestro-run.mjs starts; the `xcodebuild` that holds its driver on a simulator; and its copy of the
 * simulator's log, which grows for as long as nobody stops it.
 */
function left(device) {
  const all = execFileSync('ps', ['-axww', '-o', 'pid=,ppid=,args='], { encoding: 'utf8', maxBuffer: 64 * 2 ** 20 }).split('\n')
    .map((line) => line.match(/^\s*(\d+)\s+(\d+)\s+(.*)$/)).filter(Boolean).map(([, pid, parent, args]) => ({ pid: Number(pid), parent: Number(parent), args }))
  const cache = `${realpathSync(maestroCache())}/`
  const its = ({ args }) => (args.includes(cache) && args.includes(` --device ${device} `))
    || (args.includes('xcodebuild test-without-building ') && args.includes('/maestro-driver-') && args.includes(` id=${device} `))
    || args.endsWith(`simctl spawn ${device} log stream --style syslog`)
  const from = ({ pid }) => [pid, ...all.filter((p) => p.parent === pid).flatMap(from)]
  return [...new Set(all.filter(its).flatMap(from))]
}

function send(pid, signal) {
  try {
    process.kill(pid, signal)
  } catch (error) {
    // It ended meanwhile.
    if (error.code !== 'ESRCH') throw error
  }
}

/**
 * Ends what an earlier Maestro left on a phone whose turn is this run's now. One whose runner was killed would go on with
 * its flows beside this run's. The `xcodebuild` of one that was killed itself starts its driver again as soon as another
 * takes that driver's place, which ends the new one ("Test crashed with signal kill", then "iOS driver not ready in
 * time"), and one whose driver failed collects diagnostics for up to ten minutes (mobile-dev-inc/Maestro#3633).
 */
export async function endLeftover(device) {
  const pids = left(device)
  if (!pids.length) return
  console.log(`Ending what an earlier Maestro left on ${device}`)
  for (const pid of pids) send(pid, 'SIGTERM')
  const deadline = Date.now() + GOODBYE
  while (left(device).length) {
    if (Date.now() > deadline) for (const pid of left(device)) send(pid, 'SIGKILL')
    // sleep-ok: how often it looks again; another process's end gives no event here.
    await pause(500)
  }
}
