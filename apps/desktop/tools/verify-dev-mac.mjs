// Run only on a fresh hosted Mac, never in the maintainer's Applications folder.
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { setTimeout as delay } from 'node:timers/promises'
import { chromium } from 'playwright'
import { macOrigin, macPrefix, macTip, readMacRelease } from '../src/shared/mac-release.ts'

if (process.env.RUNNER_ENVIRONMENT !== 'github-hosted' || process.platform !== 'darwin') throw new Error('Requires a disposable Mac')
const exec = (cmd, ...args) => execFileSync(cmd, args, { encoding: 'utf8', timeout: 300_000 }).trim()
const download = (url, file) => exec('curl', '-fsSL', '--proto', '=https', '--retry', '5', '--retry-all-errors', url, '-o', file)
const candidate = process.argv.includes('--candidate')
const expected = JSON.parse(readFileSync('package.json')).version + `-dev.${process.env.GITHUB_RUN_ID}.${process.env.GITHUB_RUN_ATTEMPT}`
const installer = candidate ? 'Codync-Dev.dmg' : 'latest.dmg'
let old
if (!candidate) {
  download(macOrigin + '/' + macTip, 'tip.json')
  const release = await readMacRelease(readFileSync('tip.json', 'utf8'))
  if (release.version !== expected) throw new Error('Public feed has not switched to this run')
  old = release.previous[0]
  download('https://dev-api.codync.dev/download/macos/Codync-Dev.dmg', installer)
  if (exec('shasum', '-a', '256', installer).split(' ')[0] !== release.dmgSha256) throw new Error('Installer mismatch')
  console.log({ version: expected, sha256: release.dmgSha256 })
}
exec('codesign', '--verify', '--strict', installer)
exec('xcrun', 'stapler', 'validate', installer)
const mount = process.env.RUNNER_TEMP + '/mounted'
exec('hdiutil', 'attach', '-nobrowse', '-readonly', '-mountpoint', mount, installer)
const app = process.env.RUNNER_TEMP + '/Codync Dev.app'
const verify = path => {
  exec('codesign', '--verify', '--deep', '--strict', '-R=anchor apple generic and certificate leaf[subject.OU] = "7FUM8A8H72" and identifier "com.pokai.Codync.dev"', path)
  exec('xcrun', 'stapler', 'validate', path)
  exec('spctl', '--assess', '--type', 'execute', path)
}
verify(mount + '/Codync Dev.app')
if (old) {
  download(macOrigin + '/' + macPrefix(old) + 'Codync-Dev.zip', 'old.zip')
  exec('ditto', '-x', '-k', 'old.zip', process.env.RUNNER_TEMP)
} else exec('ditto', mount + '/Codync Dev.app', app)
exec('hdiutil', 'detach', mount)
verify(app)
const plist = app + '/Contents/Info.plist'
const bundle = () => exec('/usr/libexec/PlistBuddy', '-c', 'Print :CFBundleVersion', plist)
const before = bundle()
if (candidate) {
  download('https://github.com/leepokai/Codync/releases/latest/download/codync-macos.zip', 'stable.zip')
  exec('ditto', '-x', '-k', 'stable.zip', process.env.RUNNER_TEMP)
  const stable = process.env.RUNNER_TEMP + '/Codync.app'
  exec('codesign', '--verify', '--deep', '--strict', '-R=anchor apple generic and certificate leaf[subject.OU] = "7FUM8A8H72" and identifier "com.pokai.Codync"', stable)
  spawn(stable + '/Contents/MacOS/Codync', ['--use-mock-keychain'], { stdio: 'ignore' }).unref()
}
const health = port => JSON.parse(exec('curl', '--retry', '30', '--retry-delay', '1', '--retry-connrefused', '-fsS', `http://127.0.0.1:${port}/health`))
const child = spawn(app + '/Contents/MacOS/Codync Dev', ['--remote-debugging-port=9431', '--use-mock-keychain'], { stdio: 'ignore' })
child.unref()
exec('curl', '--retry', '12', '--retry-delay', '1', '--retry-connrefused', '-fsS', 'http://127.0.0.1:9431/json/version')
const browser = await chromium.connectOverCDP('http://127.0.0.1:9431', { timeout: 60_000 })
const context = browser.contexts()[0]
const page = context.pages()[0] ?? await context.waitForEvent('page')
await page.waitForFunction(() => window.codync?.updates)
const installed = await page.evaluate(() => window.codync.appVersion)
if (installed !== (old ?? expected)) throw new Error('Unexpected app identity: ' + installed)
await page.waitForFunction(async () => (await window.codync.host.snapshot()).local?.baseURL === 'http://127.0.0.1:19223', undefined, { timeout: 90_000 })
if (candidate) {
  const compat = JSON.parse(exec(app + '/Contents/Resources/codync-host', 'compat'))
  if (compat.environment !== 'dev' || compat.version !== expected.split('-')[0]) throw new Error('Mismatched bundled Host')
  if (health(19222).environment !== 'main' || health(19223).environment !== 'dev') throw new Error('Unexpected service identities')
  if (!(await page.evaluate(() => window.codync.updates.state())).supported) throw new Error('Missing updater')
  console.log({ installed, coexistence: true })
  await browser.close()
  process.exit(0)
}
await page.evaluate(() => window.codync.updates.check())
await page.waitForFunction(async updating => {
  const s = await window.codync.updates.state()
  if (s.error || !s.supported) throw new Error(s.error ?? 'Updater unavailable')
  return updating ? s.staged : s.lastCheck && !s.checking && !s.availableVersion
}, Boolean(old), { timeout: 300_000 })
if (old) {
  await page.evaluate(() => window.codync.updates.install())
  for (let i = 0; i < 120 && (!existsSync(plist) || bundle() === before); i++) await delay(1000)
  verify(app)
  if (bundle() !== process.env.GITHUB_RUN_NUMBER + '.' + process.env.GITHUB_RUN_ATTEMPT) throw new Error('ShipIt did not install the new bundle')
}
console.log({ installed, expected, bundle: bundle() })
await browser.close()
