// Checks tools/ci-e2e-summary.mjs: what a shard's job summary says for Maestro's and Playwright's results.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { burnInSummary, maestroSummary, playwrightRuns, playwrightSummary, withJobStatus } from './ci-e2e-summary.mjs'

// Maestro: a flow's last attempt decides it; one that failed and then passed is flaky.
const pass = maestroSummary('Android emulator · 1 of 6', [{ flow: 'a.yaml', ok: true, attempt: 1 }, { flow: 'b.yaml', ok: false, attempt: 1 }, { flow: 'b.yaml', ok: true, attempt: 2 }])
assert.match(pass, /^### ✅ Android emulator · 1 of 6: 2 flows passed, 1 flaky\n/)
assert.match(pass, /flaky\): `b\.yaml`/)
const fail = maestroSummary('Android emulator · 3 of 6', [{ flow: 'a.yaml', ok: true }, { flow: 'tasks.yaml', ok: false }, { flow: 'tasks.yaml', ok: false }, { flow: 'c.yaml', ok: false, unreported: true }], 'android-e2e-shard-3')
assert.match(fail, /^### ❌ Android emulator · 3 of 6: 2 of 3 flows failed\n/)
assert.match(fail, /\| tasks \| `apps\/maestro\/tasks\.yaml` \|/)
assert.match(fail, /\| c \(Maestro wrote no report\) \| `apps\/maestro\/c\.yaml` \|/)
assert.doesNotMatch(fail, /\| a \|/)
// The failure points at the job's own upload: the iPhone's is ios-e2e-shard-<shard>.
assert.match(fail, /the job's `android-e2e-shard-3` artifact/)
assert.match(maestroSummary('iPhone simulator · 2 of 5', [{ flow: 'tasks.yaml', ok: false }], 'ios-e2e-shard-2'), /the job's `ios-e2e-shard-2` artifact/)
// Flows a shard couldn't run (its pairing failed) are named with why, and counted apart.
const unpaired = maestroSummary('iPhone simulator · 3 of 5', [{ flow: 'welcome.yaml', ok: true }, { flow: 'tasks.yaml', ok: false, notRun: 'pairing the phone with the host failed', attempt: 0 }], 'ios-e2e-shard-3')
assert.match(unpaired, /^### ❌ iPhone simulator · 3 of 5: 1 of 2 flows failed \(1 not run\)\n/)
assert.match(unpaired, /\| tasks \(not run: pairing the phone with the host failed\) \| `apps\/maestro\/tasks\.yaml` \|/)
// Flows that never ran have no attempts or failure screens to point at.
assert.doesNotMatch(unpaired, /tried twice/)
assert.match(unpaired, /None of these flows ran[^]*job's log/)
assert.match(maestroSummary('iPhone simulator · 3 of 5', [{ flow: 'a.yaml', ok: false }, { flow: 'b.yaml', ok: false, notRun: 'pairing failed' }], 'ios-e2e-shard-3'), /Each flow that ran and failed was tried twice/)
// No results: the shard stopped first (the emulator died, the job was cancelled).
assert.match(maestroSummary('Android emulator · 2 of 6', []), /^### ⚠️ Android emulator · 2 of 6: no test results/)

// Playwright: describe titles join the spec's, the file is under e2e/, the error's first line without colours or pipes.
const spec = (title, status, line = 3, message) => ({ title, file: 'chat.spec.ts', line, tests: [{ status, results: [{ status: 'failed', error: message && { message } }] }] })
const report = {
  suites: [{ title: 'chat.spec.ts', file: 'chat.spec.ts', specs: [spec('sends', 'expected'), spec('skips', 'skipped')], suites: [
    { title: 'composer', specs: [spec('pastes', 'unexpected', 12, '\x1b[31mError: expect(a|b)\x1b[39m\n  at x'), spec('retries', 'flaky', 20)] },
  ] }],
  errors: [],
}
const red = playwrightSummary('Desktop Linux · 1 of 2', [report])
assert.match(red, /^### ❌ Desktop Linux · 1 of 2: 1 test failed, 1 passed, 1 flaky, 1 skipped\n/)
assert.match(red, /\| composer › pastes \| `e2e\/chat\.spec\.ts:12` \| Error: expect\(a\\\|b\) \|/)
assert.match(red, /flaky\): `e2e\/chat\.spec\.ts:20` composer › retries/)
const green = playwrightSummary('Desktop macOS · 2 of 2', [{ suites: [{ title: 'a.spec.ts', specs: [spec('x', 'expected')] }], errors: [] }, { suites: [{ title: 'b.spec.ts', specs: [spec('y', 'expected')] }] }])
assert.equal(green, '### ✅ Desktop macOS · 2 of 2: 2 passed\n')
// An error outside any test (global setup) fails the shard even with no failed test.
assert.match(playwrightSummary('Desktop Linux · 1 of 2', [{ suites: [], errors: [{ message: 'globalSetup threw' }] }]), /^### ❌[^]*Outside any test: globalSetup threw/)
assert.match(playwrightSummary('Desktop Linux · 1 of 2', []), /^### ⚠️/)

// A job that failed outside the reported tests (pairing, a step with no report, a timeout) is never shown as passed.
assert.equal(withJobStatus(green, 'success'), green)
assert.match(withJobStatus(green, 'failure'), /^### ⚠️ Desktop macOS · 2 of 2: 2 passed\nThe job failed outside these results/)
assert.match(withJobStatus(pass, 'cancelled'), /^### ⚠️ [^]*flaky\): `b\.yaml`\nThe job was cancelled outside these results/)
assert.equal(withJobStatus(red, 'failure'), red)

// A burn-in: one failed run fails the test, whatever its other runs did, and the table says how many.
const run = (test, ok, extra) => ({ test, file: `e2e/${test}.spec.ts`, ok, ...extra })
const burned = burnInSummary('Desktop Linux · burn-in 1 of 1', [run('a', true), run('a', false, { error: 'Error: no row\n at x' }), run('a', true), run('b', true), run('c', false, { skipped: true })], 'Traces: there.')
assert.match(burned, /^### ❌ Desktop Linux · burn-in 1 of 1: 1 of 3 changed tests failed at least once\n/)
assert.match(burned, /\| a \| `e2e\/a\.spec\.ts` \| 1 of 3 \| Error: no row \|/)
assert.match(burned, /Not burned in, skipped on this runner: `e2e\/c\.spec\.ts` c\n/)
assert.equal(burnInSummary('B', [run('a', true), run('a', true)], ''), '### ✅ B: 1 test passed every run (2 each)\n')
// Tests that only skipped themselves were never checked: no green line for them.
assert.match(burnInSummary('B', [run('a', false, { skipped: true })], ''), /^### ⚠️ B: every test skipped itself\nNot burned in/)
// Out of time (Playwright's global timeout), or nothing reported.
assert.match(burnInSummary('B', [run('a', true)], '', [{ message: 'Timed out waiting 2700s' }]), /^### ❌[^]*Outside any test: Timed out/)
assert.match(burnInSummary('B', [], ''), /^### ⚠️ B: no test results/)
assert.deepEqual(playwrightRuns([report]).map((r) => [r.test, r.file, r.ok, r.skipped]).slice(0, 3), [['sends', 'e2e/chat.spec.ts', true, false], ['skips', 'e2e/chat.spec.ts', false, true], ['composer › pastes', 'e2e/chat.spec.ts', false, false]])

// The step says whether a flow failed, its first try included, so Maestro's reports are uploaded for one that passed on its retry.
const folder = mkdtempSync(join(tmpdir(), 'ci-e2e-summary-'))
try {
  const saysFailed = (lines) => {
    const [results, output] = ['results.jsonl', 'output'].map((name) => join(folder, name))
    rmSync(output, { force: true })
    writeFileSync(results, lines.map((l) => `${JSON.stringify(l)}\n`).join(''))
    const { status } = spawnSync(process.execPath, [join(import.meta.dirname, 'ci-e2e-summary.mjs'), '--title', 'A', '--maestro', results, '--artifact', 'a'], { env: { ...process.env, GITHUB_OUTPUT: output } })
    assert.equal(status, 0)
    return existsSync(output) && readFileSync(output, 'utf8')
  }
  assert.equal(saysFailed([{ flow: 'b.yaml', ok: false, attempt: 1 }, { flow: 'b.yaml', ok: true, attempt: 2 }]), 'failed=true\n')
  assert.equal(saysFailed([{ flow: 'a.yaml', ok: true, attempt: 1 }]), false)
} finally {
  rmSync(folder, { recursive: true })
}

console.log('ci-e2e-summary: ok')
