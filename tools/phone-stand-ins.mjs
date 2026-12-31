// A computer to test the phone tools and the Maestro runner on (sandbox-phones-test.mjs, open-simulators-test.mjs,
// simulator-places-test.mjs, maestro-run-test.mjs): a home folder of its own and stand-ins for `xcrun`, `adb` and the
// emulator that keep their devices in a file, so the tests run on Linux too and never ask the real ones.
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { after } from 'node:test'

export const root = resolve(import.meta.dirname, '..')
export const skip = process.platform === 'win32' && 'the stand-ins are scripts'
const homes = [], others = []
after(() => {
  others.forEach((child) => child.kill())
  homes.forEach((home) => rmSync(home, { recursive: true }))
})

/** Puts a new file in `file`'s place: one written over is empty for a moment, which a stand-in reading it then dies on. */
function replaceFile(file, text) {
  const next = `${file}.${process.pid}`
  writeFileSync(next, text)
  renameSync(next, file)
}

/**
 * What both stand-ins share: `devices` is the file's list ({ name, serial, on }, and `hung` for a simulator that answers
 * nothing until it is shut down), `log` notes a change made to one.
 */
const STAND_IN = `#!${process.execPath}
const { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmdirSync, writeFileSync } = require('node:fs')
const { spawn, spawnSync } = require('node:child_process')
const args = process.argv.slice(2)
const file = process.env.HOME + '/' + KIND + '.json'
const devices = JSON.parse(readFileSync(file, 'utf8'))
${replaceFile}
// Two of these may change the list at the same moment, as two simulators that are shut down do, so each has it to itself
// while it changes what is there by then. One killed in the middle holds up the next for 5 s.
const change = (to) => {
  for (const end = Date.now() + 5000; Date.now() < end;) {
    try {
      mkdirSync(file + '.lock')
      break
    } catch (error) {
      if (error.code !== 'EEXIST') throw error
    }
  }
  replaceFile(file, JSON.stringify(to(JSON.parse(readFileSync(file, 'utf8')))))
  rmdirSync(file + '.lock')
}
const turn = (serial, on) => change((all) => all.map((d) => (d.serial === serial ? { ...d, on, hung: undefined } : d)))
const log = (what) => appendFileSync(process.env.HOME + '/' + KIND + '.log', what + '\\n')
const fail = (why) => { console.error(why); process.exit(2) }
// The app, opened with this token: it leaves what came of its sign-in in its data.
const openApp = (token, folder) => {
  log('token ' + token)
  // sleep-ok: how long that sign-in takes, which phone-account has to wait out.
  spawn('/bin/sh', ['-c', 'sleep 1; printf %s "$SAYS" > ' + folder + '/dev-sign-in-outcome'], { cwd: process.env.HOME, detached: true, stdio: 'ignore' }).unref()
}
`

const XCRUN = STAND_IN.replaceAll('KIND', "'ios'") + `
const [, command] = args
// A file with a dot for each call of a command that fails, as simctl's do now and then.
const fails = process.env.HOME + '/' + command + '-fails'
const left = existsSync(fails) ? readFileSync(fails, 'utf8') : ''
if (left) writeFileSync(fails, left.slice(1))
const device = devices.find((d) => d.serial === args[2])
if (args.join(' ') === '--find simctl') console.log('/simctl')
else if (command === process.env.FAIL) fail('simctl ' + command + ' broke')
else if (left) fail('Connection interrupted')
else if (device?.hung && command !== 'shutdown') fail('simctl ' + command + ' got no answer')
else if (command === 'list') console.log(JSON.stringify({ devices: { 'iOS-27-0': devices.map(({ name, serial, on }) => ({ name, udid: serial, state: on ? 'Booted' : 'Shutdown' })) } }))
else if (command === 'create') { log('made ' + args[2]); change((all) => [...all, { name: args[2], serial: 'UDID-NEW', on: false }]); console.error('No runtime specified'); console.log('UDID-NEW') }
else if (command === 'bootstatus') { console.log('Monitoring boot status'); turn(device.serial, true) }
else if (command === 'shutdown') { if (!device.on) fail('Unable to shutdown device in current state: Shutdown'); log('stopped ' + args[2]); turn(device.serial, false) }
else if (command === 'delete') change((all) => all.filter((d) => d.serial !== args[2]))
else if (command === 'get_app_container') console.log(process.env.HOME)
else if (command === 'launch') openApp(process.env.SIMCTL_CHILD_CODYNC_DEV_SIGN_IN_TICKET, 'tmp')
else if (command === 'terminate') fail('found nothing to terminate')
else if (command === 'keychain') log('emptied the Keychain of ' + args[2])
else if (command === 'spawn' && args[4] === 'read') fail('The domain/default pair does not exist')
else if (command === 'spawn') log(args.slice(4).join(' ') + ' on ' + args[2])
else fail('unexpected: ' + args.join(' '))
`

const ADB = STAND_IN.replaceAll('KIND', "'android'") + `
const asked = process.env.HOME + '/asked'
const command = args.slice(2).join(' ')
const device = devices.find((d) => d.serial === args[1] && d.on)
const stopped = !devices.find((d) => d.name === 'codync-a')?.on
if (args[0] === 'devices') {
  if (process.env.FAIL === 'poll' && stopped) fail('adb devices broke')
  console.log(['List of devices attached', ...devices.filter((d) => d.on).map((d) => d.serial + '\\t' + (d.state ?? 'device'))].join('\\n'))
} else if (command === 'shell netstat -ant') {
  if (process.env.FAIL === 'netstat') fail("error: device '" + args[1] + "' not found")
  for (const row of device.sockets ?? []) console.log(row)
} else if (command === 'emu avd name') {
  const swapped = process.env.SWAP && device.name === 'codync-a' && existsSync(asked)
  if (device.name === 'codync-a') writeFileSync(asked, '')
  console.log((swapped ? 'codync-b' : device.name) + '\\nOK')
} else if (command === 'emu kill') {
  if (process.env.FAIL === 'kill') fail('emu kill broke')
  log('stopped ' + args[1]); turn(device.serial, false)
} else if (command === 'shell getprop sys.boot_completed') console.log('1')
else if (command.startsWith('shell run-as ')) {
  // As on the phone, a shell of the app's own reads the rest, in the folder of its data.
  process.exitCode = spawnSync('/bin/sh', ['-c', args.slice(5).join(' ')], { cwd: process.env.HOME, stdio: 'inherit' }).status
} else if (command.startsWith('shell am start ')) openApp(readFileSync(process.env.HOME + '/files/dev-sign-in-ticket', 'utf8'), 'files')
else if (!command.startsWith('shell am force-stop ')) fail('unexpected: ' + args.join(' '))
`

const EMULATOR = STAND_IN.replaceAll('KIND', "'android'") + `
const name = args[args.indexOf('-avd') + 1]
if (!args.includes('-no-window')) log('opened a window')
if (args.includes('-wipe-data')) log('made ' + name)
change((all) => [...all.filter((d) => d.name !== name), { name, serial: 'emulator-5560', on: true }])
// With STAY it runs until its device is stopped, as the real one does.
const running = () => JSON.parse(readFileSync(file, 'utf8')).find((d) => d.name === name)?.on
if (process.env.STAY) setInterval(() => running() || process.exit(), 20)
`

/** The system's process list, with what a running simulator has in it. It fails as many times as `ps-fails` has dots, as on a computer with too many processes. */
const PS = `#!/bin/sh
case "$*" in *lstart=,args=*) ;; *) exec /bin/ps "$@" ;; esac
left=$(cat "$HOME/ps-fails" 2>/dev/null)
if [ -n "$left" ]; then printf %s "\${left#?}" > "$HOME/ps-fails"; exit 1; fi
/bin/ps "$@"
exec "$HOME/bin/simulators-in-ps"
`
const IN_PS = STAND_IN.replaceAll('KIND', "'ios'") + `
for (const { serial, on } of devices) if (on) console.log('    2     1 Thu Dec 31 00:00:00 2026     launchd_sim /Devices/' + serial + '/data/var/run/launchd_bootstrap.plist')
`

const OPEN = STAND_IN.replaceAll('KIND', "'ios'") + "log('opened ' + args.join(' '))\n"

/** A computer of its own: its home, the stand-ins, and these devices on each phone. */
export function computer({ ios = [], android = [], xcrun = true } = {}) {
  const home = realpathSync(mkdtempSync(join(tmpdir(), 'sandbox-phones-')))
  homes.push(home)
  const abi = process.arch === 'arm64' ? 'arm64-v8a' : 'x86_64'
  for (const dir of ['bin', 'platform-tools', 'emulator', 'avd', `system-images/android-36/google_apis/${abi}`]) mkdirSync(join(home, dir), { recursive: true })
  const script = (path, text) => writeFileSync(join(home, path), text, { mode: 0o755 })
  if (xcrun) script('bin/xcrun', XCRUN)
  script('bin/open', OPEN)
  script('bin/ps', PS)
  script('bin/simulators-in-ps', IN_PS)
  for (const nothingListens of ['lsof', 'ss']) script(`bin/${nothingListens}`, '#!/bin/sh\nexit 1\n')
  script('platform-tools/adb', ADB)
  script('emulator/emulator', EMULATOR)
  const setDevices = (kind, devices) => replaceFile(join(home, `${kind}.json`), JSON.stringify(devices))
  setDevices('ios', ios)
  setDevices('android', android)
  // Nothing but the stand-ins and /bin: the computer's own xcrun and adb are never asked.
  // Allowed the emulator: what refuses it has a test of its own.
  // Its simulators stay open, as many as there are: that an unused one is shut down (open-simulators-test.mjs) and that one
  // waits for a place (simulator-places-test.mjs) have tests of their own.
  const env = { CODYNC_ANDROID_HERE: 'its stand-in', CODYNC_SIMULATOR_IDLE_MINUTES: '0', CODYNC_MAX_PHONES: '9', HOME: home, PATH: `${home}/bin:/bin`, ANDROID_HOME: home, ANDROID_AVD_HOME: join(home, 'avd') }
  const node = (args, extra) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, args, { env: { ...env, ...extra }, encoding: 'utf8', timeout: 60_000 })
    return { status, stdout, stderr }
  }
  const run = (script, args, extra) => node([join(root, script), ...args], extra)
  const queue = join(home, '.cache/codync-maestro/queue.db')
  const sql = (text, ...values) => {
    const db = new DatabaseSync(queue, { timeout: 30_000 })
    try {
      return db.prepare(text).all(...values)
    } finally {
      db.close()
    }
  }
  return {
    home,
    /** Gives the computer these devices of a kind (`ios` or `android`), also while a run asks for them. */
    setDevices,
    on: (kind) => JSON.parse(readFileSync(join(home, `${kind}.json`), 'utf8')).filter((d) => d.on).map((d) => d.name),
    log: (kind) => readFileSync(join(home, `${kind}.log`), 'utf8').trim().split('\n'),
    /** What a statement on its queue's file returns (queue-db.mjs). */
    sql,
    /** What that file says of a simulator, if anything. */
    row: (one) => (existsSync(queue) ? sql('SELECT * FROM simulators WHERE udid = ?', one.serial)[0] : undefined),
    node,
    run,
    /** Has another process take its turn in the queue for `label`, on these phones; returns what ends it, which resolves once it is gone. What this process held, all it starts would have too. */
    takesTurn(label, phones = [], extra) {
      const other = spawn('/bin/cat', { stdio: ['pipe', 'ignore', 'ignore'] })
      others.push(other)
      const { status, stderr } = run('tools/work-queue.mjs', ['take', '--for', String(other.pid), '--label', label, '--phones', phones.join()], extra)
      if (status !== 0 || stderr) throw new Error(`${label} didn't get its turn at once: ${stderr}`)
      return () => other.kill() && once(other, 'close')
    },
    /** The same beside others, or a script of the test's own by its full path: its process, and `ended`, which resolves to what `run` returns. */
    start(script, args, extra) {
      const child = spawn(process.execPath, [resolve(root, script), ...args], { env: { ...env, ...extra } })
      const said = { stdout: '', stderr: '' }
      for (const out of ['stdout', 'stderr']) child[out].on('data', (chunk) => { said[out] += chunk })
      return { child, said, ended: new Promise((done) => child.once('close', (status) => done({ status, ...said }))) }
    },
  }
}

export const sandbox = (home, name, worktree, record = {}) => {
  const folder = join(home, `.codync-dev-${name}`)
  mkdirSync(folder)
  writeFileSync(join(folder, 'sandbox.json'), JSON.stringify({ worktree, port: 19390, ...record }))
  writeFileSync(join(folder, 'token'), 'token')
  // As `npm run dev -- --cdp` leaves it: its host refuses the computer's real agents.
  writeFileSync(join(folder, 'refused-real-agents.log'), '')
}
