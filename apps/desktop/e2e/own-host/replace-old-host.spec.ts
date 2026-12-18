import { chromium, expect, test, type Browser } from '@playwright/test'
import { execFileSync, spawn, spawnSync, type ChildProcess } from 'node:child_process'
import { appendFileSync, copyFileSync, existsSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import type { HostSnapshot } from '../../src/shared/ipc.ts'
import type { Health } from '../../src/shared/host-setup.ts'

// The host check's replacement (src/main/host-controller.ts `attachLocal`, src/shared/host-setup.ts `other_build`) on
// the real app: another build of Codync Dev's host already runs on its port, started by its own service runner but not
// at sign-in (the Run entry security software can drop), so the app finds it answering, sees it isn't its own and
// installs its own host over it, then attaches. A sandbox never gets here: it starts its host itself (CODYNC_PORT).

const desktop = resolve(__dirname, '../..')
/** The folder with the host this commit built and its service runner (desktop-e2e-platform.yml sets it). */
const built = process.env.CODYNC_E2E_OWN_HOST ?? ''
const PORT = 19223 // Codync Dev's own (host/src/environment.rs)
const CDP = 29223
const exe = (dir: string) => join(dir, 'codync-host.exe')
const RUNNER = 'codync-dev-hostw.exe'

test.skip(process.platform !== 'win32' || !process.env.CI || !built, "Installs Codync Dev's host service over the computer's own: Windows CI runners only (CODYNC_E2E_OWN_HOST).")

async function health(): Promise<Health | null> {
  try {
    const res = await fetch(`http://127.0.0.1:${PORT}/health`, { signal: AbortSignal.timeout(2000) })
    return (await res.json()) as Health
  } catch {
    return null
  }
}

/** Whether `path` (a host's binaryPath) is the binary `bin`, as Windows compares paths. */
const same = (path: string | undefined, bin: string) => path?.toLowerCase() === realpathSync.native(bin).toLowerCase()

/** The app on Codync Dev's own port and data folder, attached to over the DevTools protocol; its output goes to `log`. */
function startApp(log: string): ChildProcess {
  execFileSync(process.execPath, [join(desktop, 'tools/account-config.mjs'), 'dev'])
  // As `npm run dev` does (tools/dev.mjs): a fresh `npm ci` can leave Electron's binary undownloaded.
  if (!existsSync(join(desktop, 'node_modules/electron/path.txt'))) execFileSync(process.execPath, [join(desktop, 'node_modules/electron/install.js')])
  // Not this worker's own: Playwright's loader in NODE_OPTIONS (which electron-vite's Node would load too) and its
  // variables, nor a sandbox's port and folder.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(NODE_OPTIONS|PW_.*|PLAYWRIGHT_.*|TEST_.*|CODYNC_PORT|CODYNC_HOME)$/i.test(k)))
  // Windows names it `Path`; a second `PATH` beside it would leave which one wins to chance.
  const pathKey = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH'
  const out = openSync(log, 'a')
  return spawn('electron-vite', ['dev'], {
    cwd: desktop,
    shell: true,
    stdio: ['ignore', out, out],
    env: { ...env, [pathKey]: `${join(desktop, 'node_modules/.bin')};${env[pathKey]}`, CODYNC_HOST_BIN: exe(built), CODYNC_REMOTE_DEBUG: String(CDP), CODYNC_HEADLESS: '1', CODYNC_DEV_ONBOARDING: 'skip' },
  })
}

async function attach(): Promise<Browser> {
  await expect.poll(() => fetch(`http://127.0.0.1:${CDP}/json/version`).then((r) => r.ok, () => false), { timeout: 120_000, intervals: [1000] }).toBe(true)
  return chromium.connectOverCDP(`http://127.0.0.1:${CDP}`)
}

test('the app replaces an older host build already running and attaches to its own', async () => {
  // Another build: a copy elsewhere, with bytes past the end of the program so its hash differs too.
  const old = mkdtempSync(join(tmpdir(), 'codync-old-host-'))
  for (const file of ['codync-host.exe', RUNNER]) copyFileSync(join(built, file), join(old, file))
  appendFileSync(exe(old), 'an older build')
  let app: ChildProcess | undefined
  let browser: Browser | undefined
  try {
    spawn(join(old, RUNNER), ['serve', '--port', String(PORT)], { detached: true, stdio: 'ignore' }).unref()
    await expect.poll(async () => same((await health())?.binaryPath, exe(old)), { timeout: 60_000, intervals: [1000] }).toBe(true)

    // In test-results, which the job uploads when it fails.
    const started = Date.now()
    app = startApp(test.info().outputPath('app.log'))
    browser = await attach()
    const page = browser.contexts().flatMap((c) => c.pages()).find((p) => !p.url().startsWith('devtools://'))!
    const state = () => page.evaluate(async () => (await (window as unknown as { codync: { host: { snapshot(): Promise<HostSnapshot> } } }).codync.host.snapshot()).state)
    // Both at once, so a failure shows which host runs and what the app says about it.
    const own = realpathSync.native(exe(built)).toLowerCase()
    // Each change of the two, with the seconds since the app started: how long the replacement takes shows in the log.
    let last = ''
    await expect.poll(async () => {
      const now = { host: (await health())?.binaryPath?.toLowerCase(), app: await state() }
      if (JSON.stringify(now) !== last) console.log(`${Math.round((Date.now() - started) / 1000)} s: ${(last = JSON.stringify(now))}`)
      return now
    }, { timeout: 150_000, intervals: [1000] }).toEqual({ host: own, app: { kind: 'running' } })
  } finally {
    await browser?.close()
    if (app?.pid) spawnSync('taskkill', ['/pid', String(app.pid), '/t', '/f'])
    // Takes the service out again (its Run entry and runner), whichever build runs.
    spawnSync(exe(built), ['uninstall'])
    spawnSync('taskkill', ['/f', '/t', '/im', RUNNER])
    rmSync(old, { recursive: true, force: true })
    // Codync Dev's host log (both builds write it), whether the test passed or not.
    console.log(readFileSync(join(homedir(), '.codync-dev', 'host.log'), 'utf8').split('\n').slice(-60).join('\n'))
  }
})
