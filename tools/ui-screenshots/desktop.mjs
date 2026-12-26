// The desktop app's pictures: the renderer on made-up data in Chromium (apps/desktop/e2e/screenshots). Half a minute a side.
import { existsSync, readFileSync, rmSync, symlinkSync } from 'node:fs'
import { join } from 'node:path'
import { command } from './command.mjs'

/** What can change a picture, or what its texts are measured on, and (`except`) what in there can't. */
export const sources = ['apps/desktop', 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages',
  'apps/ios/Kit/Sources/CodyncUI/Resources/Announcements', 'web/public/demo/desktop/symbols', 'docs/reference/fixtures/long-words.json']
export const except = ['apps/desktop/src/main', 'apps/desktop/src/preload', 'apps/desktop/e2e/*.ts', '**/*.test.ts']

/**
 * The browser that draws both sides, the change's: a commit's pictures kept from another one (run.mjs) are not this run's.
 * The one installed in `head`, as its lock may name a newer one that nobody installed yet; without any, take() installs the lock's.
 */
export function drawnBy(head) {
  const json = (file) => JSON.parse(readFileSync(join(head, 'apps/desktop', file), 'utf8'))
  const installed = 'node_modules/playwright-core'
  const { version } = existsSync(join(head, 'apps/desktop', installed)) ? json(join(installed, 'package.json')) : json('package-lock.json').packages[installed]
  return `playwright-core ${version}`
}

const install = ['npm', ['ci', '--ignore-scripts', '--no-audit', '--no-fund']]
const browser = ['npx', ['playwright', 'install', '--only-shell', 'chromium']]

/** What runs a command in the folder `app`. Playwright says of each picture that it isn't there yet, and writing them is the point. */
const runner = (app, signal) => (file, args, env) =>
  command(file, args, { cwd: app, signal, env, said: (output) => output.replace(/^.*A snapshot doesn't exist at .*\n/gm, '') })

/** Measures the texts on the screens of the checkout at `root` (text-fit.spec.ts); a picture of what doesn't fit goes to `out`. */
export async function measure(root, out, { signal } = {}) {
  const app = join(root, 'apps/desktop')
  const run = runner(app, signal)
  if (!existsSync(join(app, 'node_modules'))) await run(...install)
  await run(...browser)
  await run('npm', ['run', '--silent', 'text-fit', '--', '--output', out])
}

/** Writes the pictures of the checkout at `root` to `out`; `head`, the checkout of the change, lends its browser. */
export async function take(root, out, head, { signal } = {}) {
  const app = join(root, 'apps/desktop')
  const suite = join(app, 'e2e/screenshots/playwright.config.ts')
  if (!existsSync(suite)) return
  const run = runner(app, signal)
  const modules = join(app, 'node_modules')
  const lent = join(head, 'apps/desktop')
  const lock = (dir) => readFileSync(join(dir, 'package-lock.json'), 'utf8')
  const samePackages = lock(app) === lock(lent)
  if (!existsSync(modules)) {
    if (root !== head && samePackages) symlinkSync(join(lent, 'node_modules'), modules)
    else await run(...install)
  }
  if (root === head) await run(...browser)
  // Both sides are drawn by one browser: a newer one is no change of the app's.
  else if (!samePackages) for (const name of ['@playwright/test', 'playwright', 'playwright-core']) {
    rmSync(join(modules, name), { recursive: true, force: true })
    symlinkSync(join(lent, 'node_modules', name), join(modules, name))
  }
  await run('npx', ['vite', 'build', '--config', 'vite.demo.config.ts', '--mode', 'screenshots', '--logLevel', 'warn'])
  await run('npx', ['playwright', 'test', '--config', suite, '--project=light', '--project=dark'], { CODYNC_SCREENSHOTS_DIR: out })
}
