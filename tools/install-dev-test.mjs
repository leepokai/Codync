// install-dev.sh in a made-up checkout, with stand-ins for every build and for the tailnet: `node tools/install-dev-test.mjs`.
// The packaging stand-in fails once it is reached, so no run ever gets to the steps that install on this computer.
import assert from 'node:assert/strict'
import { execFile, spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { promisify } from 'node:util'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { pathToFileURL } from 'node:url'

const repo = join(import.meta.dirname, '..')
const HOST = 'mac.tailnet.ts.net'

// `event <text>` notes what happened; `until_event <pattern>` waits for it, half a minute at most.
const LIB = `event() { echo "$1" >>"$EVENTS"; }
until_event() { n=0; until grep -qE "$1" "$EVENTS" || [ $((n += 1)) -gt 600 ]; do sleep 0.05; done; }
`
// Like Xcode: one build at a time in build/dd. The iPhone's lasts until the packaging ran beside it, or never will.
const XCODEBUILD = `cd "$(dirname "$0")/../build/dd"
case "$*" in *"Screen Dev"*) name=Screen ;; *) name=iPhone ;; esac
mkdir building 2>/dev/null || { event "$name: database is locked"; exit 65; }
event "$name build starts"
[ $name = Screen ] || until_event 'packaged|locked|fails'
rmdir building
[ $name != "$FAILS" ] || { event "$name build fails"; exit 65; }
mkdir -p Build/Products/DevRelease/CodyncDevScreen.app
event "$name build ends"`

/**
 * Runs install-dev.sh with no phone connected, the Xcode build named `fails` (Screen or iPhone) failing: the order
 * things happened in, its report and the install page it published.
 */
function installDev({ fails = '' } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'codync-install-dev-'))
  try {
    const script = (path, body) => writeFileSync(join(dir, path), `#!/bin/sh\n${LIB}${body}\n`, { mode: 0o755 })
    for (const folder of ['bin', 'tools', 'apps/desktop/tools', 'build/dd']) mkdirSync(join(dir, folder), { recursive: true })
    for (const path of ['tools/install-dev.sh', 'apps/desktop/package.json', 'apps/desktop/tools/native-screen.mjs']) copyFileSync(join(repo, path), join(dir, path))
    // Called by its full path, which only a Mac has.
    writeFileSync(join(dir, 'tools/ios-ota.sh'), readFileSync(join(repo, 'tools/ios-ota.sh'), 'utf8').replace('/usr/libexec/PlistBuddy', 'PlistBuddy'), { mode: 0o755 })
    for (const step of ['account-config', 'native-host', 'native-speech']) writeFileSync(join(dir, `apps/desktop/tools/${step}.mjs`), '')
    script('tools/xcodebuild.sh', XCODEBUILD)
    script('bin/xcodegen', "event 'project rewritten'")
    script('bin/electron-builder', "until_event 'iPhone build starts'\nevent packaged\nexit 1")
    script('bin/tailscale', `echo '{"Self":{"DNSName":"${HOST}."}}'`)
    script('bin/PlistBuddy', "echo 'Codync Dev'")
    script('bin/zip', 'echo ipa >"$2"')
    script('bin/xcrun', 'exit 1')
    for (const command of ['electron-vite', 'ditto', 'launchctl']) script(`bin/${command}`, 'exit 0')
    // The Screen step does nothing off a Mac; CI runs this on Linux.
    writeFileSync(join(dir, 'mac.mjs'), "Object.defineProperty(process, 'platform', { value: 'darwin' })\n")
    writeFileSync(join(dir, 'events'), '')
    const env = {
      PATH: `${join(dir, 'bin')}:${process.env.PATH}`, HOME: dir, TMPDIR: dir, EVENTS: join(dir, 'events'), FAILS: fails,
      NODE_OPTIONS: `--import=${pathToFileURL(join(dir, 'mac.mjs'))}`, npm_config_update_notifier: 'false',
    }
    const run = spawnSync('bash', [join(dir, 'tools/install-dev.sh')], { env, encoding: 'utf8', timeout: 120_000 })
    const page = join(dir, '.codync-ota/index.html')
    return {
      events: readFileSync(env.EVENTS, 'utf8').trim().split('\n'),
      output: run.stdout + run.stderr,
      page: existsSync(page) ? readFileSync(page, 'utf8') : 'no page',
    }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

test('direct install checks the alternate SSH and SCP route before handing off the build', t => {
  const dir = mkdtempSync(join(tmpdir(), 'codync-direct-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  for (const folder of ['bin', 'tools']) mkdirSync(join(dir, folder))
  for (const name of ['install-dev-direct.sh', 'install-dev-mac-mini.sh']) copyFileSync(join(repo, 'tools', name), join(dir, 'tools', name))
  const stub = (file, body) => writeFileSync(join(dir, file), `#!/bin/sh\n${LIB}${body}\n`, { mode: 0o755 })
  stub('bin/ssh', 'event "ssh $7"; exit "$SSH_STATUS"')
  stub('bin/scp', 'event "scp $7"; echo ok >"$8"')
  stub('tools/install-dev.sh', 'event "install $*"; exit 11')
  const events = join(dir, 'events')
  const run = (args, sshStatus = 0) => {
    writeFileSync(events, '')
    const env = { PATH: `${dir}/bin:${process.env.PATH}`, EVENTS: events, SSH_STATUS: String(sshStatus), TMPDIR: dir }
    const result = spawnSync(join(dir, 'tools/install-dev-direct.sh'), args, { env, timeout: 10_000 })
    return [result.status, readFileSync(events, 'utf8').trim().split('\n')]
  }
  const check = ['ssh mac-mini-direct', 'scp mac-mini-direct:/etc/shells']
  assert.deepEqual(run(['--check']), [0, check])
  assert.deepEqual(run([]), [11, [...check, 'install --direct']])
  assert.deepEqual(run([], 55), [55, [check[0]]])
  assert.deepEqual(run(['--typo']), [2, ['']])
  const env = { PATH: `${dir}/bin:${process.env.PATH}`, EVENTS: events, SSH_STATUS: '0', TMPDIR: dir }
  writeFileSync(events, '')
  assert.equal(spawnSync(join(dir, 'tools/install-dev-mac-mini.sh'), ['--check'], { env }).status, 0)
  assert.equal(readFileSync(events, 'utf8'), 'ssh mac-mini\nscp mac-mini:/etc/shells\n')
})

const installed = installDev()

test('Codync Screen builds before the iPhone app, which builds beside the packaging', () => {
  assert.deepEqual(installed.events, ['Screen build starts', 'Screen build ends', 'project rewritten', 'iPhone build starts', 'packaged', 'iPhone build ends'])
})

test('a Codync Screen that fails to build stops the desktop app, not the iPhone', () => {
  const { events, output } = installDev({ fails: 'Screen' })
  assert.deepEqual(events, ['Screen build starts', 'Screen build fails', 'project rewritten', 'iPhone build starts', 'iPhone build ends'])
  assert.match(output, /^failed: this Mac: build failed/m)
})

test('the iPhone line gives a web address, whose page has the button that installs', () => {
  assert.match(installed.output, new RegExp(`^iPhone: +not connected; install over the tailnet: https://${HOST}:8443/ `, 'm'))
  assert.match(installed.page, new RegExp(`<a href="itms-services://\\?action=download-manifest&amp;url=https://${HOST}:8443/manifest.plist">`))
})

test('stopping a desktop bundle leaves the same executable in another bundle running', { skip: process.platform !== 'darwin' }, async (t) => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'codync-stop-')))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const start = async (folder) => {
    const bundle = join(dir, folder, 'Codync Dev.app')
    const bin = join(bundle, 'Contents/MacOS')
    mkdirSync(bin, { recursive: true })
    const executable = join(bin, 'Codync Dev')
    copyFileSync('/bin/sleep', executable)
    await promisify(execFile)('codesign', ['--force', '--sign', '-', executable])
    const child = spawn(executable, ['60'])
    t.after(() => child.kill())
    await once(child, 'spawn')
    return { bundle, child }
  }
  const desktop = await start('desktop')
  const other = await start('other')
  const stop = () => promisify(execFile)('bash', [join(repo, 'tools/stop-desktop.sh'), desktop.bundle])
  await stop()
  assert.equal(desktop.child.signalCode, 'SIGTERM')
  await stop()
  assert.equal(other.child.exitCode, null)
  assert.equal(other.child.signalCode, null)
})
