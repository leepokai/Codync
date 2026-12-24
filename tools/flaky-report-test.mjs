// Checks tools/flaky-report.mjs: what it reads from each runner's log, and how it counts and ranks flaky tests.
import assert from 'node:assert/strict'
import { flakyIn, onGitHub, parseLog, rank, text } from './flaky-report.mjs'

const job = (...lines) => ['2026-12-15T01:00:00.0000000Z Current runner version: 2.338.2', ...lines.map((l) => `2026-12-15T01:00:01.0000000Z ${l}`)].join('\n')

// Playwright: a test that failed and passed on its retry is flaky; one that failed twice failed. A spec's line moves.
const [pw] = parseLog(job(
  '  ✘   25 e2e/chain.spec.ts:12:5 › goes on (1.0m)',
  '  ✓   26 e2e/chain.spec.ts:12:5 › goes on (retry #1) (21.7s)',
  '  \x1b[31m✘\x1b[39m  3 e2e/a.spec.ts:4:5 › breaks (120ms)',
  '  ✘  4 e2e/a.spec.ts:4:5 › breaks (retry #1) (119ms)',
  '  ✓  5 e2e/b.spec.ts:9:5 › works (2.4s)',
))
assert.deepEqual(pw.flaky, ['playwright: e2e/chain.spec.ts › goes on'])
assert.deepEqual(pw.failed, ['playwright: e2e/a.spec.ts › breaks'])
assert.deepEqual(pw.passed, ['playwright: e2e/b.spec.ts › works'])

// Maestro's lines, and nextest's: TRY n FAIL per try, FLAKY for one that passed in the end, its last FAIL when it didn't.
const [mixed] = parseLog(job(
  '[Failed] welcome (16s) (Unable to launch app com.pokai.Codync.android.dev)',
  '== Retrying welcome.yaml',
  '[Passed] welcome (18s)',
  '[Failed] new-session (3m 54s) (No visible element found: "New session")',
  '[Failed] new-session (3m 58s) (No visible element found: "New session")',
  '  TRY 1 FAIL [   8.322s] (─────────) codync-host::fallback_resend_e2e sends_at_once',
  '   FLAKY 2/3 [   8.512s] ( 480/3081) codync-host::fallback_resend_e2e sends_at_once',
  '  TRY 3 FAIL [   5.047s] ( 394/3059) codync-host::agent_kept_e2e keeps_its_number',
  '        PASS [   0.012s] ( 395/3059) codync-host::store tests::works',
))
assert.deepEqual(mixed.flaky.sort(), ['maestro: welcome', 'nextest: codync-host::fallback_resend_e2e sends_at_once'])
assert.deepEqual(mixed.failed.sort(), ['maestro: new-session', 'nextest: codync-host::agent_kept_e2e keeps_its_number'])

// The instrumented suite names only what failed; a finished suite counts the rest as passed.
const [inst] = parseLog(job('Error in hardwareKeys(com.codync.android.TerminalSurfaceTest):', 'Tests run: 230,  Failures: 1'))
assert.deepEqual([inst.failed, inst.passed], [['instrumented: TerminalSurfaceTest.hardwareKeys'], ['instrumented: *']])

// A burn-in job's runs aren't retries: its own red check holds the pull request that changed them.
assert.deepEqual(parseLog(job('> playwright test -c e2e/playwright.config.ts e2e/x.spec.ts --repeat-each=10 --retries=0', '  ✘  1 e2e/x.spec.ts:1:1 › x (1s)', '  ✓  2 e2e/x.spec.ts:1:1 › x (1s)')), [])
// Each job of the run's log is read apart: a test failed in one job and passed in another is no retry.
const osJob = (os, ...lines) => job(`Complete job name: test (${os})`, ...lines)
const failed = '  TRY 3 FAIL [   5.047s] ( 394/3059) codync-host::store tests::t'
const passed = '        PASS [   0.012s] ( 395/3059) codync-host::store tests::t'
const split = parseLog(osJob('windows-latest', failed) + '\n' + osJob('ubuntu-latest', passed))
assert.deepEqual(split.map((j) => [j.job, j.flaky]), [['test (windows-latest)', []], ['test (ubuntu-latest)', []]])
// Nor does rerunning both prove anything while the failing one fails again; it does once that same job passes.
assert.deepEqual([...flakyIn([split, split])], [])
assert.deepEqual([...flakyIn([split, parseLog(osJob('windows-latest', passed))])], [['nextest: codync-host::store tests::t', 'rerun']])
// A pass before the failure is no retry: host.yml runs the sandbox tests again under bubblewrap in the same job.
const [twice] = parseLog(osJob('ubuntu-latest', passed, failed))
assert.deepEqual([twice.flaky, twice.failed], [[], ['nextest: codync-host::store tests::t']])

// A rerun of the same commit: failed in attempt 1, passed in attempt 2. An instrumented test passes by not being named.
const a1 = { job: 'j', flaky: ['maestro: x'], failed: ['nextest: t', 'instrumented: C.m', 'maestro: broken'], passed: [] }
const a2 = { job: 'j', flaky: [], failed: ['maestro: broken'], passed: ['nextest: t', 'instrumented: *'] }
assert.deepEqual([...flakyIn([[a1], [a2]])].sort(), [['instrumented: C.m', 'rerun'], ['maestro: x', 'retry'], ['nextest: t', 'rerun']])
// An attempt whose log couldn't be read proves nothing.
assert.deepEqual([...flakyIn([[a1], null])], [['maestro: x', 'retry']])

// Ranked by the runs it was flaky in, then the latest; runs it failed for good in are counted beside.
const runOf = (url, date, ...attempts) => ({ url, branch: 'b', sha: 's', date, attempts })
const ranked = rank([
  runOf('u1', '2026-12-14', [{ flaky: ['maestro: x'], failed: [], passed: [] }]),
  runOf('u2', '2026-12-15', [{ flaky: ['maestro: x', 'nextest: t'], failed: [], passed: [] }]),
  runOf('u3', '2026-12-15', [{ flaky: [], failed: ['maestro: x'], passed: [] }]),
])
assert.deepEqual(ranked.map((t) => [t.suite, t.test, t.count, t.failed]), [['maestro', 'x', 2, 1], ['nextest', 't', 1, 0]])
assert.deepEqual(ranked[0].runs.map((r) => r.url), ['u2', 'u1'])
const report = text({ since: '2026-12-09', until: '2026-12-15', runsRead: 3, tests: ranked, skipped: { unfinished: 1, neverStarted: 0, fork: 2 }, unread: [{ conclusion: 'cancelled' }], notOnGitHub: [] }, 1)
assert.match(report, /^Flaky tests in CI, 2026-12-09 to 2026-12-15 \(UTC\): 2 in 3 runs\n\n1\. 2× maestro: x\n   2 on a retry, 0 on a rerun; also failed for good in 1 runs/)
assert.match(report, /… and 1 more \(--top\)\.\n\nNot covered: 1 runs still going, 0 never approved to start, 2 from forks \(--forks reads them\), 1 run attempts whose log couldn't be read \(1 of them cancelled\)\.$/)

// A workflow merged to dev alone is unknown to GitHub, which answers 404 for its runs: it is left out, and named.
assert.deepEqual(onGitHub(['host.yml', 'new-nightly.yml'], ['.github/workflows/host.yml', '.github/workflows/kit.yml']), [['host.yml'], ['new-nightly.yml']])
assert.match(text({ runsRead: 0, tests: [], skipped: {}, unread: [], notOnGitHub: ['new-nightly.yml'] }, 1), /\nNo runs yet of new-nightly\.yml: /)

console.log('flaky-report: ok')
