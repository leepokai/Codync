import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

// Each DevTools connection (`connectOverCDP`) gets a `playwright-artifacts-*` folder in the temporary folder, where
// `trace: 'retain-on-failure'` records every test: screencast frames, network bodies and snapshots of the whole app,
// about 10 GB over a full run. Playwright deletes it only when that connection closes cleanly, which a run that ends
// its workers doesn't wait for, so they piled up by the hundred. A run gets a temporary folder of its own instead
// (the traces of failed tests are copied to test-results first), and its teardown deletes it whole.

/** The folder this run's processes take as their temporary folder, set once in the runner; workers inherit it. */
export const RUN_TMP = 'CODYNC_E2E_TMP'

export function useRunTmp() {
  if (process.env[RUN_TMP]) return
  const dir = mkdtempSync(join(tmpdir(), 'codync-e2e-'))
  process.env[RUN_TMP] = dir
  // os.tmpdir() reads TMPDIR on macOS and Linux, TEMP and TMP on Windows.
  for (const name of ['TMPDIR', 'TEMP', 'TMP']) process.env[name] = dir
}

export default function globalTeardown() {
  const dir = process.env[RUN_TMP]
  if (dir) rmSync(dir, { recursive: true, force: true })
}
