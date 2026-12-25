import { join } from 'node:path'
import { defineConfig } from '@playwright/test'

/** Where the pictures go: tools/ui-screenshots passes one folder for the base and one for the change. */
const out = process.env.CODYNC_SCREENSHOTS_DIR ?? join(__dirname, '../../test-results/screenshots')

// The app's main screens as pictures (docs/guides/ui-screenshots.md), to compare a change with its base. Not a check of
// its own: every run writes the pictures anew, and tools/ui-screenshots compares two runs. What does fail is a text that
// doesn't fit its box on one of them. No Electron and no host: the website demo's build (vite.demo.config.ts, `--mode
// screenshots`), the real renderer on made-up data, in a browser.
export default defineConfig({
  testDir: '.',
  outputDir: '../../test-results/screenshots-run',
  fullyParallel: true,
  // A CI runner does nothing else meanwhile; half of the cores elsewhere (Playwright's default).
  workers: process.env.CI ? '100%' : undefined,
  forbidOnly: true,
  timeout: 15_000,
  reporter: 'dot',
  updateSnapshots: 'all',
  snapshotPathTemplate: join(out, '{projectName}/{arg}{ext}'),
  // `toHaveScreenshot` shoots until two pictures in a row are the same, with animations ended and the caret hidden.
  expect: { toHaveScreenshot: { animations: 'disabled', caret: 'hide', scale: 'css' } },
  use: {
    baseURL: 'https://demo.invalid/demo/desktop/',
    viewport: { width: 1280, height: 800 },
    locale: 'en-US',
    timezoneId: 'UTC',
    // The orb and the bots draw one still frame (useReduceMotion).
    contextOptions: { reducedMotion: 'reduce' },
    // The same page always draws the same pixels: a tile is drawn whole, never patched where something changed (its
    // soft edges would then depend on what was hovered before).
    launchOptions: { args: ['--disable-partial-raster', '--num-raster-threads=1', '--disable-lcd-text', '--font-render-hinting=none', '--force-color-profile=srgb'] },
  },
  projects: [
    { name: 'light', testMatch: 'screens.spec.ts', use: { colorScheme: 'light' } },
    { name: 'dark', testMatch: 'screens.spec.ts', use: { colorScheme: 'dark' } },
    // A check, of the change alone: `npm run text-fit`.
    { name: 'text', testMatch: ['text-fit.spec.ts', 'ruler.spec.ts'] },
    { name: 'long-text', testMatch: ['text-fit.spec.ts', 'cut-text.spec.ts'], metadata: { words: 'long' } },
  ],
})
