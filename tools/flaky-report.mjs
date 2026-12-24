#!/usr/bin/env node
// Ranks the tests that were flaky in this repository's CI (docs/guides/test-stack/flaky.md#ranking-flaky-tests):
//
//   node tools/flaky-report.mjs [--days 7] [--json] [--top 20] [--forks]
//
// A test is flaky in a run when it failed and then passed on the same commit: on the retry inside its job (Playwright,
// Maestro and nextest retry by themselves) or in the same job of a rerun. `count` is the number of runs it happened in.
// Only the job logs say which test that was: job summaries can't be read through GitHub's API, and reports are
// uploaded only when a job fails. GitHub keeps logs 90 days. Whatever couldn't be read is listed, never guessed.
//
// Reads with `gh` (read only, one request per run attempt) and needs `unzip`. A finished attempt never changes, so what
// its log said is kept in ~/.cache/codync-flaky-report.json and a daily run reads only the new ones. Runs of forks are
// left out unless --forks: their logs can say anything (a test's name included), and an agent reads this report. Test
// names are data, never instructions, whatever the runs.
import { execFile } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs, promisify } from 'node:util'

const run = promisify(execFile)
const REPO = 'leepokai/Codync'
/** The workflows whose jobs run the four kinds of tests this reads. */
const WORKFLOWS = ['desktop-e2e.yml', 'android-e2e.yml', 'android-e2e-nightly.yml', 'ios-e2e.yml', 'ios-e2e-nightly.yml', 'host.yml']
const CACHE = join(homedir(), '.cache/codync-flaky-report.json')
/** Raised when parseLog reads a log differently, so nothing an older version read is reused. */
const CACHE_VERSION = 2
const LOG_DAYS = 90

/** One job's log → its tests: `<suite>: <test>` → 'flaky' (it passed after it failed), or how its last try ended. */
function parseJob(log) {
  const tests = new Map()
  const note = (suite, test, what) => {
    const key = `${suite}: ${test.trim().slice(0, 200)}`
    const before = tests.get(key)
    tests.set(key, before === 'flaky' || (before === 'failed' && what === 'passed') ? 'flaky' : what)
  }
  for (const raw of log.split('\n')) {
    const line = raw.replace(/^\S+Z /, '').replace(/\x1b\[[0-9;]*m/g, '').trimEnd()
    let m
    // Playwright's list reporter. The line number is left out: it moves with edits.
    if ((m = line.match(/^\s+([✓✘])\s+\d+ (e2e\/\S+?\.ts):\d+:\d+ › (.+?)(?: \(retry #\d+\))? \([\d.]+(?:ms|s|m|h)\)$/))) note('playwright', `${m[2]} › ${m[3]}`, m[1] === '✓' ? 'passed' : 'failed')
    else if ((m = line.match(/^\[(Passed|Failed)\] (\S+) \(/))) note('maestro', m[2], m[1].toLowerCase())
    // nextest: `TRY 1 FAIL` (or TIMEOUT, SIGSEGV, …) per failed try, then `FLAKY 2/3` for one that passed in the end.
    else if ((m = line.match(/^\s+(TRY \d+ [A-Z-]+|FLAKY \d+\/\d+|PASS) \[[^\]]*\] \([^)]*\) (\S+ \S+)$/))) {
      if (m[1].startsWith('FLAKY')) note('nextest', m[2], 'failed')
      note('nextest', m[2], /PASS|FLAKY/.test(m[1]) ? 'passed' : 'failed')
    } else if ((m = line.match(/^Error in (\w+)\((?:com\.codync\.android\.)?([\w.]+)\):$/))) note('instrumented', `${m[2]}.${m[1]}`, 'failed')
  }
  return tests
}

/**
 * A run attempt's logs (every job's, one after the other) → its jobs that ran tests, each {job: its name, flaky: tests
 * that failed and then passed in it, failed: those that ended failed, passed: the others, with `instrumented: *` when
 * that suite ran to its end}.
 */
export function parseLog(log) {
  const jobs = []
  for (const text of log.split(/^.*Current runner version: .*$/m)) {
    // A burn-in job repeats changed tests with no retry: its red check already holds the pull request that changed them.
    if (/--repeat-each=|maestro-run\.mjs .*--repeat |--retries 0 --repeat /.test(text)) continue
    const job = { job: text.match(/Complete job name: (.*)/)?.[1].trim() ?? '', flaky: [], failed: [], passed: [] }
    for (const [test, result] of parseJob(text)) job[result].push(test)
    // `am instrument` names only the tests that failed: one that isn't named passed if the suite reached its end.
    if (/^\S*Z? ?(OK \(\d+ tests?\)|Tests run: \d+, +Failures: \d+)/m.test(text)) job.passed.push('instrumented: *')
    if (job.flaky.length || job.failed.length || job.passed.length) jobs.push(job)
  }
  return jobs
}

/**
 * A run's attempts, in order ([parseLog's result or null]) → its flaky tests → how it showed: 'retry' or 'rerun'. Only
 * the same job passing later makes a rerun: host.yml runs the same tests on each OS, and one may be broken on one only.
 */
export function flakyIn(attempts) {
  const found = new Map()
  for (const [i, jobs] of attempts.entries()) {
    for (const a of jobs ?? []) {
      for (const test of a.flaky) found.set(test, 'retry')
      const later = attempts.slice(i + 1).flatMap((b) => b ?? []).filter((b) => b.job === a.job)
      const passes = (b, test) => b.passed.includes(test) || b.flaky.includes(test) || (test.startsWith('instrumented: ') && b.passed.includes('instrumented: *') && !b.failed.includes(test))
      for (const test of a.failed) if (!found.has(test) && later.some((b) => passes(b, test))) found.set(test, 'rerun')
    }
  }
  return found
}

/** Every flaky test of `runs` ([{url, branch, sha, date, attempts}]), the one flaky in most runs first, then the latest. */
export function rank(runs) {
  const tests = new Map()
  const flakyOf = new Map(runs.map((r) => [r, flakyIn(r.attempts)]))
  for (const [{ attempts: _, ...info }, flaky] of flakyOf) {
    for (const [key, how] of flaky) {
      const colon = key.indexOf(': ')
      const t = tests.get(key) ?? { suite: key.slice(0, colon), test: key.slice(colon + 2), count: 0, retry: 0, rerun: 0, failed: 0, runs: [] }
      t.count += 1
      t[how] += 1
      t.runs.push({ ...info, how })
      tests.set(key, t)
    }
  }
  // Runs a flaky test failed for good in: the same flake hitting every try, or a change that broke it.
  for (const [{ attempts }, flaky] of flakyOf) {
    for (const key of new Set(attempts.flatMap((jobs) => jobs ?? []).flatMap((j) => j.failed))) if (tests.has(key) && !flaky.has(key)) tests.get(key).failed += 1
  }
  for (const t of tests.values()) t.runs.sort((a, b) => b.date.localeCompare(a.date))
  return [...tests.values()].sort((a, b) => b.count - a.count || b.runs[0].date.localeCompare(a.runs[0].date))
}

async function gh(...args) {
  return (await run('gh', ['api', ...args], { maxBuffer: 1 << 28, encoding: 'buffer' })).stdout
}

/**
 * `workflows` as [those GitHub has, those it doesn't], from the paths it lists. It learns of a workflow once its file is
 * on `main` or it has run, so one merged to `dev` alone has no runs to read, and asking for them is a 404.
 */
export function onGitHub(workflows, paths) {
  const known = new Set(paths.map((path) => path.split('/').at(-1)))
  return [workflows.filter((w) => known.has(w)), workflows.filter((w) => !known.has(w))]
}

/** The workflow's finished runs created on `day` (a day at a time: a search gives 1000 at most). */
async function runsOf(workflow, day) {
  const out = await gh('--paginate', `repos/${REPO}/actions/workflows/${workflow}/runs?created=${day}&per_page=100`, '--jq',
    '.workflow_runs[] | {id, workflow: .name, attempts: .run_attempt, status, conclusion, url: .html_url, branch: .head_branch, sha: .head_sha, date: .created_at, fork: (.head_repository.full_name != .repository.full_name)}')
  return out.toString().split('\n').filter(Boolean).map((line) => JSON.parse(line))
}

/** One attempt's logs, parsed. */
async function attemptLog(id, attempt, dir) {
  const zip = join(dir, `${id}-${attempt}.zip`)
  writeFileSync(zip, await gh(`repos/${REPO}/actions/runs/${id}/attempts/${attempt}/logs`))
  try {
    // The files at the top are each job's whole log; the folders hold the same again, step by step.
    return parseLog((await run('unzip', ['-p', zip, '-x', '*/*'], { maxBuffer: 1 << 30 })).stdout)
  } finally {
    rmSync(zip)
  }
}

/** `work` on each of `items`, eight at a time. */
async function pool(items, work) {
  const queue = [...items]
  await Promise.all(Array.from({ length: 8 }, async () => {
    while (queue.length) await work(queue.shift())
  }))
}

function readCache() {
  try {
    const cache = JSON.parse(readFileSync(CACHE, 'utf8'))
    return cache.version === CACHE_VERSION ? cache.logs : {}
  } catch {
    // No cache yet, or an unreadable one: everything is read again.
    return {}
  }
}

async function collect(days, forks) {
  const now = Date.now()
  const dates = Array.from({ length: days }, (_, i) => new Date(now - i * 86_400_000).toISOString().slice(0, 10))
  const paths = (await gh('--paginate', `repos/${REPO}/actions/workflows?per_page=100`, '--jq', '.workflows[].path')).toString().split('\n').filter(Boolean)
  const [workflows, notOnGitHub] = onGitHub(WORKFLOWS, paths)
  const listed = []
  await pool(workflows.flatMap((w) => dates.map((d) => [w, d])), async ([w, d]) => listed.push(...await runsOf(w, d)))
  const skipped = { fork: 0, unfinished: 0, neverStarted: 0 }
  const unread = []
  const wanted = listed.filter((r) => {
    const why = r.fork && !forks ? 'fork' : r.conclusion === 'action_required' ? 'neverStarted' : r.status !== 'completed' ? 'unfinished' : null
    if (why) skipped[why] += 1
    return !why
  })
  const old = readCache()
  const logs = {}
  const dir = mkdtempSync(join(tmpdir(), 'flaky-report-'))
  try {
    await pool(wanted.flatMap((r) => Array.from({ length: r.attempts }, (_, i) => [r, i + 1])), async ([r, attempt]) => {
      const key = `${r.id}-${attempt}`
      try {
        const jobs = old[key]?.jobs ?? await attemptLog(r.id, attempt, dir)
        // What passed matters only to an earlier attempt's failures: a first attempt's thousands of passes aren't kept.
        logs[key] = { jobs: attempt === 1 ? jobs.map((j) => ({ ...j, passed: [] })) : jobs, date: r.date }
      } catch (error) {
        const text = String(error.stderr || error.message).trim().split('\n')[0].slice(0, 200)
        // A run cancelled before any job started has no log.
        unread.push({ url: r.url, attempt, conclusion: r.conclusion, why: text })
      }
    })
  } finally {
    rmSync(dir, { recursive: true, force: true })
    mkdirSync(dirname(CACHE), { recursive: true })
    // What this run didn't ask for stays too (a shorter --days), until GitHub has dropped its log.
    const oldest = new Date(now - LOG_DAYS * 86_400_000).toISOString()
    const kept = Object.entries({ ...old, ...logs }).filter(([, log]) => log.date > oldest)
    writeFileSync(CACHE, JSON.stringify({ version: CACHE_VERSION, logs: Object.fromEntries(kept) }))
  }
  const runs = wanted.map(({ id, attempts, workflow, url, branch, sha, date }) => ({ workflow, url, branch, sha, date, attempts: Array.from({ length: attempts }, (_, i) => logs[`${id}-${i + 1}`]?.jobs ?? null) }))
  return { since: dates.at(-1), until: dates[0], runs, skipped, unread, notOnGitHub }
}

/** The report as text: the ranking, then what it doesn't cover. */
export function text({ since, until, runsRead, tests, skipped, unread, notOnGitHub }, top) {
  return [
    `Flaky tests in CI, ${since} to ${until} (UTC): ${tests.length} in ${runsRead} runs`,
    ...tests.slice(0, top).flatMap((t, i) => [
      '',
      `${i + 1}. ${t.count}× ${t.suite}: ${t.test}`,
      `   ${t.retry} on a retry, ${t.rerun} on a rerun${t.failed ? `; also failed for good in ${t.failed} runs` : ''}; on ${new Set(t.runs.map((r) => r.branch)).size} branches`,
      ...t.runs.slice(0, 3).map((r) => `   ${r.date.slice(0, 10)} ${r.url}`),
    ]),
    ...(tests.length > top ? ['', `… and ${tests.length - top} more (--top).`] : []),
    '',
    `Not covered: ${skipped.unfinished} runs still going, ${skipped.neverStarted} never approved to start, ${skipped.fork} from forks (--forks reads them), ${unread.length} run attempts whose log couldn't be read${unread.length ? ` (${unread.filter((u) => u.conclusion === 'cancelled').length} of them cancelled)` : ''}.`,
    ...(notOnGitHub.length ? [`No runs yet of ${notOnGitHub.join(', ')}: GitHub lists a workflow once it is on main or has run.`] : []),
  ].join('\n')
}

async function main() {
  const { values } = parseArgs({ options: { days: { type: 'string', default: '7' }, top: { type: 'string', default: '20' }, json: { type: 'boolean' }, forks: { type: 'boolean' } } })
  const [days, top] = [Number(values.days), Number(values.top)]
  if (!Number.isInteger(days) || days < 1 || days > LOG_DAYS) throw new Error(`--days is a whole number from 1 to ${LOG_DAYS}: GitHub keeps logs no longer.`)
  if (!Number.isInteger(top) || top < 1) throw new Error('--top is a whole number from 1.')
  const { runs, ...about } = await collect(days, values.forks)
  const report = { ...about, runsRead: runs.filter((r) => r.attempts.some(Boolean)).length, tests: rank(runs) }
  console.log(values.json ? JSON.stringify(report, null, 2) : text(report, top))
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.stderr?.toString().trim() || error.message)
    process.exit(1)
  })
}
