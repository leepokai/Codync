// A sandbox's two test phones, held to the same cases: their tools, stop-port.mjs, maestro-run.mjs and phone-account.mjs
// against a stand-in `xcrun`, `adb` and emulator that keep their devices in a file (so it runs on Linux too):
// node tools/sandbox-phones-test.mjs
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { after, test } from 'node:test'
import { phones } from './sandbox-phones.mjs'

const root = resolve(import.meta.dirname, '..')
const skip = process.platform === 'win32' && 'the stand-ins are scripts'
const homes = []
after(() => homes.forEach((home) => rmSync(home, { recursive: true })))

/** What both stand-ins share: `devices` is the file's list ({ name, serial, on }), `log` notes a change made to one. */
const STAND_IN = `#!${process.execPath}
const { appendFileSync, existsSync, readFileSync, writeFileSync } = require('node:fs')
const { spawn, spawnSync } = require('node:child_process')
const args = process.argv.slice(2)
const file = process.env.HOME + '/' + KIND + '.json'
const devices = JSON.parse(readFileSync(file, 'utf8'))
const save = (list) => writeFileSync(file, JSON.stringify(list))
const log = (what) => appendFileSync(process.env.HOME + '/' + KIND + '.log', what + '\\n')
const fail = (why) => { console.error(why); process.exit(2) }
// The app: it leaves what came of its sign-in in its data.
// sleep-ok: how long that sign-in takes, which phone-account has to wait out.
const openApp = (folder) => spawn('/bin/sh', ['-c', 'sleep 1; mkdir -p ' + folder + '; printf %s "$SAYS" > ' + folder + '/dev-sign-in-outcome'], { cwd: process.env.HOME, detached: true, stdio: 'ignore' }).unref()
`

const XCRUN = STAND_IN.replaceAll('KIND', "'ios'") + `
const [, command] = args
const device = devices.find((d) => d.serial === args[2])
if (args.join(' ') === '--find simctl') console.log('/simctl')
else if (command === process.env.FAIL) fail('simctl ' + command + ' broke')
else if (command === 'list') console.log(JSON.stringify({ devices: { 'iOS-27-0': devices.map(({ name, serial, on }) => ({ name, udid: serial, state: on ? 'Booted' : 'Shutdown' })) } }))
else if (command === 'create') { log('made ' + args[2]); save([...devices, { name: args[2], serial: 'UDID-NEW', on: false }]); console.error('No runtime specified'); console.log('UDID-NEW') }
else if (command === 'bootstatus') { console.log('Monitoring boot status'); device.on = true; save(devices) }
else if (command === 'shutdown') { if (!device.on) fail('Unable to shutdown device in current state: Shutdown'); log('stopped ' + args[2]); device.on = false; save(devices) }
else if (command === 'delete') save(devices.filter((d) => d !== device))
else if (command === 'get_app_container') console.log(process.env.HOME)
else if (command === 'launch') { log('token ' + process.env.SIMCTL_CHILD_CODYNC_DEV_SIGN_IN_TICKET); openApp('tmp') }
else fail('unexpected: ' + args.join(' '))
`

const ADB = STAND_IN.replaceAll('KIND', "'android'") + `
const asked = process.env.HOME + '/asked'
const command = args.slice(2).join(' ')
const device = devices.find((d) => d.serial === args[1] && d.on)
const stopped = !devices.find((d) => d.name === 'codync-a')?.on
if (args[0] === 'devices') {
  if (process.env.FAIL === 'poll' && stopped) fail('adb devices broke')
  console.log(['List of devices attached', ...devices.filter((d) => d.on).map((d) => d.serial + '\\tdevice')].join('\\n'))
} else if (command === 'emu avd name') {
  const swapped = process.env.SWAP && device.name === 'codync-a' && existsSync(asked)
  if (device.name === 'codync-a') writeFileSync(asked, '')
  console.log((swapped ? 'codync-b' : device.name) + '\\nOK')
} else if (command === 'emu kill') {
  if (process.env.FAIL === 'kill') fail('emu kill broke')
  log('stopped ' + args[1]); device.on = false; save(devices)
} else if (command === 'shell getprop sys.boot_completed') console.log('1')
else if (command.startsWith('shell run-as ')) {
  // As on the phone, a shell of the app's own reads the rest, in the folder of its data.
  process.exitCode = spawnSync('/bin/sh', ['-c', args.slice(5).join(' ')], { cwd: process.env.HOME, stdio: 'inherit' }).status
} else if (command.startsWith('shell am start ')) { log('token ' + readFileSync(process.env.HOME + '/files/dev-sign-in-ticket', 'utf8')); openApp('files') }
else if (!command.startsWith('shell am force-stop ')) fail('unexpected: ' + args.join(' '))
`

const EMULATOR = STAND_IN.replaceAll('KIND', "'android'") + `
const name = args[args.indexOf('-avd') + 1]
if (!args.includes('-no-window')) log('opened a window')
if (args.includes('-wipe-data')) log('made ' + name)
save([...devices.filter((d) => d.name !== name), { name, serial: 'emulator-5560', on: true }])
`

const OPEN = STAND_IN.replaceAll('KIND', "'ios'") + "log('opened ' + args.join(' '))\n"

/** A computer of its own: its home, the stand-ins, and these devices on each phone. */
function computer({ ios = [], android = [], xcrun = true } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'sandbox-phones-'))
  homes.push(home)
  const abi = process.arch === 'arm64' ? 'arm64-v8a' : 'x86_64'
  for (const dir of ['bin', 'platform-tools', 'emulator', 'avd', `system-images/android-36/google_apis/${abi}`]) mkdirSync(join(home, dir), { recursive: true })
  const script = (path, text) => writeFileSync(join(home, path), text, { mode: 0o755 })
  if (xcrun) script('bin/xcrun', XCRUN)
  script('bin/open', OPEN)
  for (const nothingListens of ['lsof', 'ss']) script(`bin/${nothingListens}`, '#!/bin/sh\nexit 1\n')
  script('platform-tools/adb', ADB)
  script('emulator/emulator', EMULATOR)
  writeFileSync(join(home, 'ios.json'), JSON.stringify(ios))
  writeFileSync(join(home, 'android.json'), JSON.stringify(android))
  // Nothing but the stand-ins and /bin: the computer's own xcrun and adb are never asked.
  const env = { HOME: home, PATH: `${home}/bin:/bin`, ANDROID_HOME: home, ANDROID_AVD_HOME: join(home, 'avd') }
  const node = (args, extra) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, args, { env: { ...env, ...extra }, encoding: 'utf8', timeout: 60_000 })
    return { status, stdout, stderr }
  }
  return {
    home,
    on: (kind) => JSON.parse(readFileSync(join(home, `${kind}.json`), 'utf8')).filter((d) => d.on).map((d) => d.name),
    log: (kind) => readFileSync(join(home, `${kind}.log`), 'utf8').trim().split('\n'),
    node,
    run: (script, args, extra) => node([join(root, script), ...args], extra),
  }
}

const sandbox = (home, name, worktree, record = {}) => {
  const folder = join(home, `.codync-dev-${name}`)
  mkdirSync(folder)
  writeFileSync(join(folder, 'sandbox.json'), JSON.stringify({ worktree, port: 19390, ...record }))
  writeFileSync(join(folder, 'token'), 'token')
}

for (const [kind, { script, prefix }] of Object.entries(phones)) {
  const serial = { ios: 'UDID-NEW', android: 'emulator-5560' }[kind]

  test(`${kind}: start makes the sandbox's phone once and prints its serial alone, and stop keeps it`, { skip }, () => {
    const device = `${prefix}fix-x`
    const mac = computer()
    const say = (command) => {
      const { status, stdout, stderr } = mac.run(script, [command, 'fix-x'])
      assert.equal(status, 0, stderr)
      return stdout
    }
    assert.equal(say('serial'), '\n')
    assert.equal(say('start'), `${serial}\n`)
    assert.equal(say('start'), `${serial}\n`)
    assert.equal(say('serial'), `${serial}\n`)
    assert.equal(say('stop'), `stopped ${device}\n`)
    assert.equal(say('stop'), `${device} isn't running\n`)
    assert.equal(say('serial'), '\n')
    assert.equal(say('start'), `${serial}\n`)
    assert.deepEqual(mac.log(kind), [`made ${device}`, `stopped ${serial}`])
    assert.equal(say('delete'), `deleted ${device}\n`)
    assert.equal(say('delete'), `no ${device}\n`)
    assert.deepEqual(mac.on(kind), [])
  })

  test(`${kind}: start --window shows the phone`, { skip }, () => {
    const mac = computer()
    const { status, stdout, stderr } = mac.run(script, ['start', 'fix-x', '--window'])
    assert.deepEqual([status, stdout], [0, `${serial}\n`], stderr)
    assert.ok(mac.log(kind).includes({ ios: 'opened devices://device/open?id=UDID-NEW', android: 'opened a window' }[kind]))
  })

  test(`${kind}: the default sandbox is the worktree's`, { skip }, () => {
    const mac = computer()
    assert.equal(mac.run(script, ['stop']).stdout, `${prefix}${basename(root)} isn't running\n`)
    assert.match(mac.run(script, []).stderr, new RegExp(`Usage: node ${script} start\\|serial\\|stop\\|delete`))
  })

  test(`${kind}: a device that isn't a sandbox's is never touched`, { skip }, async () => {
    const own = { ios: ['iPhone 17', 'Codync-icons', 'Codync Pages E2E'], android: ['codync_api36', 'codync_worktree', 'Pixel_7'] }[kind]
    for (const device of [...own, `${prefix}x/../../other`, `${prefix}..`, `${prefix}a\\b`, prefix]) {
      for (const action of ['start', 'stop', 'remove']) {
        await assert.rejects(async () => phones[kind][action](device), /isn't a worktree/, `${action} ${device}`)
      }
    }
  })
}

const a = { ios: { name: 'Codync a', serial: 'UDID-A', on: true }, android: { name: 'codync-a', serial: 'emulator-5554', on: true } }
/** Beside sandbox a's phones: sandbox b's, and someone's own. */
const running = {
  ios: [{ name: 'iPhone 17', serial: 'UDID-OWN', on: true }, { name: 'Codync b', serial: 'UDID-B', on: true }, a.ios],
  android: [{ name: 'codync_api36', serial: 'emulator-5558', on: true }, { name: 'codync-b', serial: 'emulator-5556', on: true }, a.android],
}
const others = { ios: ['iPhone 17', 'Codync b'], android: ['codync_api36', 'codync-b'] }
const stop = (mac, extra) => mac.run('tools/stop-port.mjs', ['--sandbox', '--dir', dirname(mac.home), '--name', 'a'], extra)

test('stopping a sandbox stops its two phones and no other, and again is safe', { skip }, () => {
  const mac = computer(running)
  sandbox(mac.home, 'a', dirname(mac.home))
  const first = stop(mac)
  assert.equal(first.status, 0, first.stderr)
  assert.equal(first.stdout, 'Stopped iPhone simulator Codync a\nStopped Android emulator codync-a\n')
  assert.deepEqual({ ios: mac.on('ios'), android: mac.on('android') }, others)
  assert.deepEqual(stop(mac), { status: 0, stdout: '', stderr: '' })
  assert.deepEqual([...mac.log('ios'), ...mac.log('android')], ['stopped UDID-A', 'stopped emulator-5554'])
})

test("a sandbox whose name no phone can have stops without a word about phones", { skip }, () => {
  const mac = computer(running)
  sandbox(mac.home, 'a..b', dirname(mac.home))
  assert.deepEqual(mac.run('tools/stop-port.mjs', ['--sandbox', '--dir', dirname(mac.home), '--name', 'a..b']), { status: 0, stdout: '', stderr: '' })
})

test("another worktree's sandbox of that name keeps its phones", { skip }, () => {
  const mac = computer(running)
  sandbox(mac.home, 'a', '/another/worktree')
  assert.equal(stop(mac).stdout, 'No matching sandbox in this worktree.\n')
  assert.deepEqual({ ios: mac.on('ios').length, android: mac.on('android').length }, { ios: 3, android: 3 })
})

for (const [why, extra, left] of [
  ['simctl can\'t list', { FAIL: 'list' }, /simctl list broke/],
  ['the simulator won\'t shut down', { FAIL: 'shutdown' }, /simctl shutdown broke/],
  ['the emulator won\'t stop', { FAIL: 'kill' }, /emu kill/],
  ['adb fails after the stop', { FAIL: 'poll' }, /devices/],
  ['another emulator took the serial', { SWAP: 'yes' }, /emulator-5554 changed before shutdown/],
]) {
  test(`a phone that doesn't stop fails the stop and not the other phone: ${why}`, { skip }, () => {
    const mac = computer(running)
    sandbox(mac.home, 'a', dirname(mac.home))
    const { status, stderr } = stop(mac, extra)
    assert.notEqual(status, 0)
    assert.match(stderr, left)
    const [failed, other] = ['list', 'shutdown'].includes(extra.FAIL) ? ['ios', 'android'] : ['android', 'ios']
    assert.deepEqual(mac.on(other), others[other])
    if (extra.FAIL !== 'poll') assert.deepEqual(mac.on(failed), running[failed].map((d) => d.name))
  })
}

test('a computer without simulators says so, and still stops the emulator', { skip }, () => {
  const linux = computer({ android: running.android, xcrun: false })
  for (const command of ['start', 'serial', 'stop', 'delete']) {
    const { status, stdout, stderr } = linux.run('tools/ios-simulator.mjs', [command, 'a'])
    assert.deepEqual([status, stdout], [1, ''], command)
    assert.match(stderr, process.platform === 'darwin' ? /needs Xcode/ : /needs a Mac/)
  }
  sandbox(linux.home, 'a', dirname(linux.home))
  assert.equal(stop(linux).stdout, 'Stopped Android emulator codync-a\n')
})

/** Clerk, for the helper's own requests: the sandbox's account exists, and its next token is `ticket-1`. */
const CLERK = `data:text/javascript,globalThis.fetch = async (url) => Response.json(url.endsWith('/sign_in_tokens') ? { token: 'ticket-1' } : url.includes('?') ? [{ id: 'user_1' }] : {})`

for (const [kind, data] of Object.entries({ ios: 'tmp', android: 'files' })) {
  const signIn = (says) => {
    const mac = computer(running)
    sandbox(mac.home, 'a', root)
    // What an earlier sign-in left.
    mkdirSync(join(mac.home, data))
    writeFileSync(join(mac.home, data, 'dev-sign-in-outcome'), 'earlier@example.com')
    const result = mac.node(['--import', CLERK, join(root, 'apps/desktop/tools/phone-account.mjs'), `--${kind}`, '--name', 'a'], { CODYNC_CLERK_SECRET_KEY: 'sk_test_x', SAYS: says })
    return { ...result, log: mac.log(kind) }
  }

  test(`${kind}: signing the sandbox's phone in ends once its app is in the account`, { skip }, () => {
    const { status, stdout, stderr, log } = signIn('sandbox-a+clerk_test@example.com')
    assert.equal(status, 0, stderr)
    assert.equal(stdout, `Signed the ${phones[kind].kind} ${a[kind].serial} into sandbox-a+clerk_test@example.com (sandbox a).\n`)
    assert.deepEqual(log, ['token ticket-1'])
  })

  test(`${kind}: a phone whose app didn't get into the account fails with what the app says`, { skip }, () => {
    for (const says of ["Couldn't sign in to the test account: the ticket expired", 'someone@example.com']) {
      const { status, stdout, stderr } = signIn(says)
      assert.deepEqual([status, stdout], [1, ''])
      assert.ok(stderr.includes(`isn't in sandbox-a+clerk_test@example.com. Its app says: ${says}\n`), stderr)
    }
  })
}

test('npm run dev names a running phone and its serial, else the command that starts it', { skip }, () => {
  const mac = computer({ ios: [a.ios, { name: 'Codync off', serial: 'UDID-OFF', on: false }], android: [a.android] })
  const hints = (name, extra) => {
    const code = `import { phoneHint, phonesHere } from '${join(root, 'tools/sandbox-phones.mjs')}'; for (const p of phonesHere()) console.log(phoneHint(p, '${name}'))`
    return mac.node(['--input-type=module', '-e', code], extra).stdout.trim().split('\n')
  }
  assert.deepEqual(hints('a'), ['"Codync a" UDID-A', '"codync-a" emulator-5554'])
  assert.deepEqual(hints('new'), ['node tools/ios-simulator.mjs start new  (makes "Codync new" first)', 'node tools/android-emulator.mjs start new  (makes "codync-new" first)'])
  assert.equal(hints('off')[0], 'node tools/ios-simulator.mjs start off')
  assert.match(hints('a', { FAIL: 'list' })[0], /^node tools\/ios-simulator.mjs start a {2}\(.*simctl list broke/)
})

test("the Maestro runner finds either of the sandbox's phones, or says how to start it", { skip }, () => {
  const name = basename(root)
  const mac = computer({ ios: [{ ...a.ios, name: `Codync ${name}` }], android: [{ ...a.android, name: `codync-${name}` }] })
  sandbox(mac.home, name, root)
  const devices = (...args) => mac.run('tools/maestro-run.mjs', ['--tags', 'smoke', '--dry-run', ...args])
  const covered = process.platform === 'darwin' ? 'UDID-A' : 'emulator-5554'
  assert.match(devices().stdout, new RegExp(`--device ${covered} test`))
  assert.match(devices('--phones', 'ios').stdout, /--device UDID-A test/)
  assert.match(devices('--phones', 'android').stdout, /--device emulator-5554 test/)
  assert.match(devices('--phones', 'ios,android').stdout, /--device UDID-A,emulator-5554 test --shard-all 2/)
  assert.match(devices('--phones', 'windows').stderr, /No phone windows: --phones takes ios,android/)
  assert.match(devices('--phones', '').stderr, /No phone to run on/)
  writeFileSync(join(mac.home, 'ios.json'), '[]')
  assert.match(devices('--phones', 'ios').stderr, new RegExp(`No running iPhone simulator "Codync ${name}": \`node tools/ios-simulator.mjs start ${name}\` boots it`))
  // In CI too: another emulator that runs is never taken for it.
  writeFileSync(join(mac.home, 'android.json'), JSON.stringify([{ name: 'test', serial: 'emulator-5554', on: true }]))
  assert.match(mac.run('tools/maestro-run.mjs', ['--tags', 'smoke', '--dry-run', '--phones', 'android'], { CI: 'true' }).stderr, /No running Android emulator/)
})

test("the Maestro runner tests a named sandbox of this worktree's on that sandbox's phones, and no other worktree's", { skip }, () => {
  const mac = computer(running)
  sandbox(mac.home, 'a', root, { port: 19391 })
  sandbox(mac.home, 'b', '/another/worktree')
  const named = (name, phones) => mac.run('tools/maestro-run.mjs', ['--tags', 'smoke', '--dry-run', '--name', name, '--phones', phones])
  assert.match(named('a', 'ios').stdout, /--device UDID-A test .*HOST_PORT=19391/)
  assert.match(named('a', 'android').stdout, /--device emulator-5554 test .*HOST_PORT=19391/)
  assert.match(named('b', 'ios').stderr, /The sandbox b belongs to \/another\/worktree/)
})
