#!/usr/bin/env node
// One e2e shard's result as Markdown for its job summary ($GITHUB_STEP_SUMMARY), so a failure shows on the pull
// request's checks page without opening the log (docs/guides/test-stack/desktop.md#a-shard-of-the-desktop-e2e):
//
//   node tools/ci-e2e-summary.mjs --title "Android emulator · 3 of 6" --maestro <results.jsonl> --artifact android-e2e-shard-3
//   node tools/ci-e2e-summary.mjs --title "Desktop Linux · 1 of 2" --playwright <report.json> [<report.json> …]
//   --burn-in: every run of a test counts (docs/guides/test-stack/ci-jobs.md#burn-in), none is a retry.
//   --job-status <the job's status so far> keeps a job that failed outside these results from reading as passed.
//
// Maestro's results are the lines tools/maestro-run.mjs --results appends (one per flow and attempt); Playwright's are
// its JSON reporter's files. A missing or empty file is a shard that stopped before its tests reported. Prints the
// Markdown and always exits 0: the shard's own steps fail the job. When a Maestro flow failed, its first try included, the
// step's output `failed` is `true`, for the upload of Maestro's reports.
import { appendFileSync, existsSync, readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

/** A table cell: one line, no pipes, at most `max` characters. */
const cell = (text, max = 160) => {
  const line = String(text ?? '').replace(/\x1b\[[0-9;]*m/g, '').split('\n').map((l) => l.trim()).find(Boolean) ?? ''
  const short = line.length > max ? `${line.slice(0, max - 1)}…` : line
  return short.replaceAll('|', '\\|')
}

const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`

const stopped = (title) => `### ⚠️ ${title}: no test results\nThe shard stopped before its tests reported: see the job's log.\n`

/**
 * Maestro: each flow's last attempt decides it; a flow that failed first and then passed is flaky. `artifact` names
 * the job's upload with Maestro's reports.
 */
export function maestroSummary(title, lines, artifact) {
  const flows = new Map()
  for (const { flow, ok, unreported, notRun } of lines) {
    const seen = flows.get(flow) ?? { failedOnce: false }
    flows.set(flow, { ok, unreported: Boolean(unreported), notRun, failedOnce: seen.failedOnce || !ok })
  }
  if (!flows.size) return stopped(title)
  const all = [...flows.entries()].map(([flow, r]) => ({ flow, ...r }))
  const failed = all.filter((f) => !f.ok)
  const flaky = all.filter((f) => f.ok && f.failedOnce)
  const passed = all.length - failed.length
  const flakyLine = flaky.length ? `Passed on a retry (flaky): ${flaky.map((f) => `\`${f.flow}\``).join(', ')}\n` : ''
  if (!failed.length) return `### ✅ ${title}: ${plural(passed, 'flow')} passed${flaky.length ? `, ${flaky.length} flaky` : ''}\n${flakyLine}`
  const note = (f) => (f.notRun ? ` (not run: ${cell(f.notRun, 80)})` : f.unreported ? ' (Maestro wrote no report)' : '')
  const rows = failed.map((f) => `| ${f.flow.replace(/\.yaml$/, '')}${note(f)} | \`apps/maestro/${f.flow}\` |`)
  const notRun = failed.filter((f) => f.notRun).length
  return [
    `### ❌ ${title}: ${failed.length} of ${plural(all.length, 'flow')} failed${notRun ? ` (${notRun} not run)` : ''}`,
    '| Flow | File |', '| --- | --- |', ...rows, '',
    flakyLine,
    failed.length > notRun
      ? `Each flow that ran and failed was tried twice. Maestro's report per flow and the screen at the failure: the job's \`${artifact}\` artifact.\n`
      : "None of these flows ran, so there is no Maestro report or failure screen: see the job's log for why.\n",
  ].join('\n')
}

/**
 * A burn-in's tests, from each one's runs ({test, file, ok, skipped, error}): one failed run fails the test, and how many
 * did is how flaky it is. A test that only skipped itself was never checked, so it is named.
 */
export function burnInSummary(title, runs, reports, errors = []) {
  if (!runs.length && !errors.length) return stopped(title)
  const tests = new Map()
  for (const { test, file, ok, skipped, error } of runs) {
    const key = `${file} ${test}`
    const seen = tests.get(key) ?? { test, file, ran: 0, failed: 0, error: null }
    if (!skipped) seen.ran += 1
    if (!skipped && !ok) seen.failed += 1
    seen.error ??= error
    tests.set(key, seen)
  }
  const all = [...tests.values()]
  const failed = all.filter((t) => t.failed)
  const unchecked = all.filter((t) => !t.ran)
  const uncheckedLine = unchecked.length ? `Not burned in, skipped on this runner: ${unchecked.map((t) => `\`${t.file}\` ${cell(t.test, 80)}`).join(', ')}\n` : ''
  const times = [...new Set(all.filter((t) => t.ran).map((t) => t.ran))].sort((a, b) => a - b).join(' to ')
  if (!failed.length && !errors.length) {
    const checked = all.length - unchecked.length
    return `### ${checked ? '✅' : '⚠️'} ${title}: ${checked ? `${plural(checked, 'test')} passed every run (${times} each)` : 'every test skipped itself'}\n${uncheckedLine}`
  }
  return [
    `### ❌ ${title}: ${failed.length} of ${plural(all.length, 'changed test')} failed at least once`,
    ...(failed.length ? ['| Test | File | Failed runs | First error |', '| --- | --- | --- | --- |', ...failed.map((t) => `| ${cell(t.test)} | \`${t.file}\` | ${t.failed} of ${t.ran} | ${cell(t.error)} |`), ''] : []),
    ...errors.map((e) => `Outside any test: ${cell(e.message)}`),
    uncheckedLine,
    `A changed test that fails now and then is fixed here, not rerun. ${reports}\n`,
  ].join('\n')
}

/** Every test of a Playwright JSON report, with the describe titles above it. */
function tests(suite, path = []) {
  const here = suite.title && !suite.title.endsWith('.ts') ? [...path, suite.title] : path
  return [
    ...(suite.specs ?? []).flatMap((spec) => spec.tests.map((test) => ({ title: [...here, spec.title].join(' › '), file: spec.file, line: spec.line, test }))),
    ...(suite.suites ?? []).flatMap((child) => tests(child, here)),
  ]
}

/** Each test of the Playwright reports as a run for `burnInSummary`. */
export const playwrightRuns = (reports) => reports.flatMap((r) => (r.suites ?? []).flatMap((s) => tests(s))).map(({ title, file, test }) => ({
  test: title, file: `e2e/${file}`, ok: test.status === 'expected', skipped: test.status === 'skipped', error: test.results?.findLast((r) => r.error)?.error?.message,
}))

/** Playwright: the failed and flaky tests of every report, with each failure's first error line. */
export function playwrightSummary(title, reports) {
  if (!reports.length) return stopped(title)
  const all = reports.flatMap((r) => (r.suites ?? []).flatMap((s) => tests(s)))
  const count = (status) => all.filter((t) => t.test.status === status).length
  const errors = reports.flatMap((r) => r.errors ?? [])
  const failed = all.filter((t) => t.test.status === 'unexpected')
  const flaky = all.filter((t) => t.test.status === 'flaky')
  const counts = [`${count('expected')} passed`, flaky.length && `${flaky.length} flaky`, count('skipped') && `${count('skipped')} skipped`].filter(Boolean).join(', ')
  const flakyLine = flaky.length ? `Passed on a retry (flaky): ${flaky.map((t) => `\`e2e/${t.file}:${t.line}\` ${cell(t.title, 80)}`).join(', ')}\n` : ''
  if (!failed.length && !errors.length) return `### ✅ ${title}: ${counts}\n${flakyLine}`
  const error = (t) => cell(t.test.results?.findLast((r) => r.error)?.error?.message)
  const rows = failed.map((t) => `| ${cell(t.title)} | \`e2e/${t.file}:${t.line}\` | ${error(t)} |`)
  return [
    `### ❌ ${title}: ${plural(failed.length, 'test')} failed, ${counts}`,
    ...(failed.length ? ['| Test | File | Error |', '| --- | --- | --- |', ...rows, ''] : []),
    ...errors.map((e) => `Outside any test: ${cell(e.message)}`),
    flakyLine,
    'Traces and the Playwright report: the job\'s `desktop-e2e-report-*` artifact.\n',
  ].join('\n')
}

/**
 * A passed summary on a job that didn't succeed: something outside the reported tests failed it (pairing, a step that
 * writes no report, a timeout), so it reads as a warning instead.
 */
export function withJobStatus(markdown, status) {
  if (!status || status === 'success' || !markdown.startsWith('### ✅')) return markdown
  return `${markdown.replace('### ✅', '### ⚠️')}The job ${status === 'cancelled' ? 'was cancelled' : 'failed'} outside these results: see the job's log.\n`
}

/** A file's text, or null when the shard never wrote it. */
const read = (file) => (existsSync(file) ? readFileSync(file, 'utf8').trim() || null : null)

function main() {
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { title: { type: 'string' }, maestro: { type: 'string' }, artifact: { type: 'string' }, playwright: { type: 'boolean' }, 'job-status': { type: 'string' }, 'burn-in': { type: 'boolean' } } })
  if (!values.title || (!values.maestro && !values.playwright) || (values.maestro && !values.artifact)) throw new Error('Usage: node tools/ci-e2e-summary.mjs --title <title> --maestro <results.jsonl> --artifact <name> | --playwright <report.json> […]')
  if (values.maestro) {
    const text = read(values.maestro)
    const lines = text ? text.split('\n').map((line) => JSON.parse(line)) : []
    if (process.env.GITHUB_OUTPUT && lines.some((l) => !l.ok)) appendFileSync(process.env.GITHUB_OUTPUT, 'failed=true\n')
    const summary = values['burn-in']
      ? burnInSummary(values.title, lines.map((l) => ({ test: l.flow.replace(/\.yaml$/, ''), file: `apps/maestro/${l.flow}`, ok: l.ok, error: l.notRun && `not run: ${l.notRun}` })), `Maestro's report per flow: the job's \`${values.artifact}\` artifact.`)
      : maestroSummary(values.title, lines, values.artifact)
    return process.stdout.write(withJobStatus(summary, values['job-status']))
  }
  const reports = positionals.map(read).filter(Boolean).map((text) => JSON.parse(text))
  if (values['burn-in']) {
    const summary = burnInSummary(values.title, playwrightRuns(reports), 'Traces and the Playwright report: the job\'s `desktop-e2e-report-burn-in-*` artifact.', reports.flatMap((r) => r.errors ?? []))
    return process.stdout.write(withJobStatus(summary, values['job-status']))
  }
  process.stdout.write(withJobStatus(playwrightSummary(values.title, reports), values['job-status']))
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main()
  } catch (error) {
    // Still a line in the summary: an unreadable report is worth seeing, but never fails the job by itself.
    console.log(`### ⚠️ e2e summary failed: ${cell(error instanceof Error ? error.message : String(error))}`)
  }
}
