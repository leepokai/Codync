import { defineConfig } from '@playwright/test'
import { useRunTmp } from './run-tmp.ts'

useRunTmp()

// Desktop e2e attaches to this worktree's running sandbox (`npm run dev -- --cdp`) instead of
// launching Electron itself: the sandbox owns the host, data and sign-in, and one app runs per
// worktree, so one worker here. Worktrees run in parallel with each other.
export default defineConfig({
  testDir: '.',
  testMatch: '**/*.spec.ts',
  // Each has a config of its own and needs no sandbox: own-host/ runs on CI only, screenshots/ through
  // tools/ui-screenshots.
  testIgnore: ['own-host/**', 'screenshots/**'],
  workers: 1,
  // One retry in CI: a spec that passes on it is reported as flaky and the run passes, as the host's tests do.
  retries: process.env.CI ? 1 : 0,
  // CI's macOS runners take about twice as long as a developer's Mac: the longest specs (login profiles, voice server)
  // ran 22 to 30 s there against Playwright's 30 s default, so they failed on load alone. Waits are on conditions,
  // so the budget costs nothing on a pass.
  timeout: 60_000,
  // Assertions wait on the sandbox host, which starts a scripted agent's process for many of them: 5 s missed a
  // start under load on CI (work.spec.ts's `addWork`).
  expect: { timeout: 10_000 },
  // Notes the sandbox's bots and login profiles before the run and deletes the ones its specs left (leftovers.ts).
  globalSetup: './leftovers.ts',
  // Deletes the run's temporary folder, Playwright's trace recordings with it (run-tmp.ts).
  globalTeardown: './run-tmp.ts',
  // Fails the run when a spec made the sandbox host refuse a real agent, naming it (real-agent-guard.ts).
  reporter: [['list'], ['./real-agent-guard.ts']],
  outputDir: '../test-results',
  use: { trace: 'retain-on-failure' },
})
