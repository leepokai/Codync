import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

// Each DevTools connection (`connectOverCDP`) gets a `playwright-artifacts-*` folder in the temporary folder, where
// `trace: 'retain-on-failure'` records every test: about 90 MB each, mostly the network log of the dev server's
// unbundled `/@fs/` modules, plus the run's screencast, about 10 GB over a full run. Playwright deletes it when the run
// ends, but a run that is killed (a timeout, Ctrl-C) leaves it, so they piled up by the hundred. A run gets a temporary
// folder of its own instead (the traces of failed tests are copied to test-results first), and its teardown deletes it
// whole; what a killed run leaves, tools/cleanup-dev-leftovers.py deletes a day later.

/** The folder this run's processes take as their temporary folder, set once in the runner; workers inherit it. */
const RUN_TMP = 'CODYNC_E2E_TMP'

export function useRunTmp() {
  if (process.env[RUN_TMP]) return
  const dir = mkdtempSync(join(tmpdir(), 'codync-e2e-'))
  process.env[RUN_TMP] = dir
  // os.tmpdir() reads TMPDIR on macOS and Linux, TEMP and TMP on Windows.
  for (const name of ['TMPDIR', 'TEMP', 'TMP']) process.env[name] = dir
  // A config load that runs no tests (`--list`, an editor's test explorer) never reaches the teardown.
  process.once('exit', removeRunTmp)
}

/** Playwright's global teardown, and the runner's exit: deletes the run's folder, best effort (a process still
 * writing to it can fail the removal; tools/cleanup-dev-leftovers.py takes what is left). */
export function removeRunTmp() {
  const dir = process.env[RUN_TMP]
  if (!dir) return
  try {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  } catch {
    // Left for tools/cleanup-dev-leftovers.py.
  }
}

export default removeRunTmp
