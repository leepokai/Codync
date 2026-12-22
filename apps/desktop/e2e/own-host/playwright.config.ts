import { defineConfig } from '@playwright/test'

// The app as a user runs it: no sandbox, Codync Dev's own port and data folder, the host installed as its service
// (`codync-host install`). It takes over the computer's Codync Dev host, so it runs on CI runners only (the specs skip
// themselves elsewhere): desktop-e2e-platform.yml's `own-host` job, on Windows.
export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.ts',
  workers: 1,
  retries: 0,
  timeout: 360_000,
  expect: { timeout: 10_000 },
  reporter: [['list']],
  outputDir: '../../test-results',
  use: { trace: 'retain-on-failure' },
})
