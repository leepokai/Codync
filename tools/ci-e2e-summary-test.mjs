// Checks tools/ci-e2e-summary.mjs: what a shard's job summary says for Maestro's and Playwright's results.
import assert from 'node:assert/strict'
import { maestroSummary, playwrightSummary, withJobStatus } from './ci-e2e-summary.mjs'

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

console.log('ci-e2e-summary: ok')
