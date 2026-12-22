// install-dev.sh in a made-up checkout, with stand-ins for every build and for the tailnet: `node tools/install-dev-test.mjs`.
// The packaging stand-in fails once it is reached, so no run ever gets to the steps that install on this computer.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

const repo = join(dirname(fileURLToPath(import.meta.url)), '..')
const HOST = 'mac.tailnet.ts.net'

// `event <text>` notes what happened; `until_event <pattern>` waits for it, half a minute at most.
const LIB = `event() { echo "$1" >>"$EVENTS"; }
until_event() { n=0; until grep -qE "$1" "$EVENTS" || [ $((n += 1)) -gt 600 ]; do sleep 0.05; done; }
`
// Like Xcode: one build at a time in build/dd. The iPhone's lasts until the packaging ran beside it, or never will.
const XCODEBUILD = `case "$*" in *"Screen Dev"*) name=Screen ;; *) name=iPhone ;; esac
mkdir build/dd/building 2>/dev/null || { event "$name: database is locked"; exit 65; }
event "$name build starts"
[ $name = Screen ] || until_event 'packaged|locked|fails'
rmdir build/dd/building
[ "$name$SCREEN" != Screenbroken ] || { event 'Screen build fails'; exit 65; }
mkdir -p build/dd/Build/Products/DevRelease/CodyncDevScreen.app
event "$name build ends"
`

/** Runs install-dev.sh with no phone connected: the order things happened in, its report and the install page it published. */
function installDev({ screen = '' } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'codync-install-dev-'))
  try {
    const script = (path, body) => writeFileSync(join(dir, path), `#!/bin/sh\n${LIB}cd "${dir}"\n${body}`, { mode: 0o755 })
    for (const folder of ['bin', 'tools', 'apps/desktop/tools', 'build/dd']) mkdirSync(join(dir, folder), { recursive: true })
    for (const path of ['tools/install-dev.sh', 'apps/desktop/package.json', 'apps/desktop/tools/native-screen.mjs']) copyFileSync(join(repo, path), join(dir, path))
    // Called by its full path, which only a Mac has.
    writeFileSync(join(dir, 'tools/ios-ota.sh'), readFileSync(join(repo, 'tools/ios-ota.sh'), 'utf8').replace('/usr/libexec/PlistBuddy', 'PlistBuddy'), { mode: 0o755 })
    for (const step of ['account-config', 'native-host', 'native-speech']) writeFileSync(join(dir, `apps/desktop/tools/${step}.mjs`), '')
    script('tools/xcodebuild.sh', XCODEBUILD)
    script('bin/xcodegen', "event 'project rewritten'\n")
    script('bin/electron-builder', "until_event 'iPhone build starts'\nevent packaged\nexit 1\n")
    script('bin/tailscale', `[ "$1" != status ] || echo '{"Self":{"DNSName":"${HOST}."}}'\n`)
    script('bin/PlistBuddy', "echo 'Codync Dev'\n")
    script('bin/xcrun', 'exit 1\n')
    for (const command of ['electron-vite', 'ditto', 'launchctl']) script(`bin/${command}`, 'exit 0\n')
    writeFileSync(join(dir, 'bin/zip'), '#!/bin/sh\necho ipa >"$2"\n', { mode: 0o755 })
    // The Screen step does nothing off a Mac; CI runs this on Linux.
    writeFileSync(join(dir, 'mac.mjs'), "Object.defineProperty(process, 'platform', { value: 'darwin' })\n")
    writeFileSync(join(dir, 'events'), '')
    const env = {
      PATH: `${join(dir, 'bin')}:${process.env.PATH}`, HOME: dir, TMPDIR: dir, EVENTS: join(dir, 'events'), SCREEN: screen,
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

const installed = installDev()

test('Codync Screen builds before the iPhone app, which builds beside the packaging', () => {
  assert.deepEqual(installed.events, ['Screen build starts', 'Screen build ends', 'project rewritten', 'iPhone build starts', 'packaged', 'iPhone build ends'])
})

test('a Codync Screen that fails to build stops the desktop app, not the iPhone', () => {
  const { events, output } = installDev({ screen: 'broken' })
  assert.deepEqual(events, ['Screen build starts', 'Screen build fails', 'project rewritten', 'iPhone build starts', 'iPhone build ends'])
  assert.match(output, /^failed: this Mac: build failed/m)
})

test('the iPhone line gives a web address, whose page has the button that installs', () => {
  assert.match(installed.output, new RegExp(`^iPhone: +not connected; install over the tailnet: https://${HOST}:8443/ `, 'm'))
  assert.match(installed.page, new RegExp(`<a href="itms-services://\\?action=download-manifest&amp;url=https://${HOST}:8443/manifest.plist">`))
})
