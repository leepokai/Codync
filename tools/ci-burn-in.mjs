#!/usr/bin/env node
// Plans one e2e workflow's jobs (docs/guides/test-stack/ci-jobs.md#burn-in): the whole suite's shards, and for a pull request
// that adds or edits tests, burn-in jobs that run those tests alone, many times over with no retry, so a flaky one
// fails here and not on someone else's pull request a week later.
//
//   node tools/ci-burn-in.mjs desktop|android|ios --shards <n> [--times <times.json>] [--burn-in]
//   node tools/ci-burn-in.mjs android --flows <file>.yaml[,…] [--times <times.json>]
//
// A phone's shards name their flows, split by how long each took in the last runs (--times: tools/maestro-times.mjs), so
// every shard comes from one plan and one run again gets the same flows. --flows plans a run of those flows alone
// (tools/android-cloud.mjs), on as few phones as keep it short; without any, no phone.
//
// Run at the checkout's root, on the pull request's merge commit (HEAD^1 is the base). Without --burn-in (a push, the
// nightly run, a release pull request) there are only the suite's shards. Writes `jobs` (the job matrix: name, id,
// args for the runner, burnIn) to $GITHUB_OUTPUT, and what it picked and left out to the job summary.
// File names come from the pull request: one outside NAME stops the plan, so none reaches a shell.
import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync, readdirSync, realpathSync } from 'node:fs'
import { basename, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { flowsWith, narrow, readFlow } from './maestro-flows.mjs'
import { readRuns, split, weighed } from './maestro-times.mjs'

/** What a test file may be called: the names go into the runner's arguments. */
const NAME = /^[A-Za-z0-9][A-Za-z0-9_-]*(\.spec\.ts|\.yaml)$/
/** A changed helper picks the tests that name it, up to this many; one that more share is the whole suite's to check. */
const OWN_HELPER = 3

/** Stops the plan at a test whose name could reach a shell. */
function mustBeNamed(dir, file) {
  if (!NAME.test(file)) throw new Error(`${dir}/${JSON.stringify(file)}: name a test with letters, digits, - and _ only, so CI can pass it to the runner.`)
}

/** The arguments of a phone suite's `count` shards: every flow CI can run, in exactly one of them. */
export function phoneShards(count, runs, flows = narrow(flowsWith([], [], true), { ci: true })) {
  for (const { file } of flows) mustBeNamed('apps/maestro', file)
  return split(flows, count, runs).map((files) => `--flows ${files.join(',')}`)
}

/** The flows' time on one phone of a run someone chose flows for, in seconds, and its most phones: a phone takes 5 minutes to be ready. */
const CHOSEN_SECONDS = 600
const CHOSEN_PHONES = 3
/** What a flow takes at the least, in seconds: what counts while no run has timed them (GitHub kept no times). */
const FLOW_SECONDS = 20

/** The shards' arguments for these flows alone, each of which CI must be able to run. */
export function chosenShards(files, runs) {
  const flows = narrow(flowsWith([], files), { ci: true })
  const cannot = files.filter((file) => !flows.some((flow) => flow.file === file))
  if (cannot.length) throw new Error(`Not a flow CI runs: ${cannot.map((file) => JSON.stringify(file)).join(', ')}.`)
  if (!flows.length) return []
  const seconds = weighed(flows, runs).reduce((sum, flow) => sum + Math.max(flow.seconds, FLOW_SECONDS), 0)
  return phoneShards(Math.min(CHOSEN_PHONES, flows.length, Math.ceil(seconds / CHOSEN_SECONDS)), runs, flows)
}

/**
 * Each suite: its shards' arguments, and for the burn-in its tests' folder and ending, how often a burn-in runs a test,
 * how much one job takes (`weight` of each test file) and how many jobs there are at most.
 */
export const SUITES = {
  // Only release pull requests and the nightly run it, and neither burns in.
  ios: { shards: phoneShards },
  desktop: {
    dir: 'apps/desktop/e2e', ending: '.spec.ts', repeat: 10, perJob: 12, maxJobs: 4,
    // A file's tests, so work.spec.ts (33) counts for more than a file with one.
    weight: (text) => Math.max(1, text.match(/^\s*test(\.only)?\(/gm)?.length ?? 0),
    skip: () => null,
    // Playwright splits by file, and two shards end within a few minutes of each other.
    shards: (n) => Array.from({ length: n }, (_, at) => `--shard=${at + 1}/${n}`),
    // Playwright splits the repeats across shards too, so one long file can fill several jobs. The slowed-down app gets
    // three times the test budget; the run stops itself before the job's limit, so its summary is still written, and
    // after ten failures: a test that hangs the app fails every one after it, 30 s each.
    burnIn: (files, i, n, repeat) => `${files.map((f) => `e2e/${f}`).join(' ')} --repeat-each=${repeat} --retries=0 --timeout=180000 --global-timeout=2700000 --max-failures=10 --shard=${i}/${n}`,
  },
  android: {
    dir: 'apps/maestro', ending: '.yaml', repeat: 3, perJob: 3, maxJobs: 4,
    weight: () => 1,
    skip: (text) => (readFlow(text).notInCI ? 'not in CI (its header says why)' : null),
    shards: phoneShards,
    burnIn: (files, i, n, repeat) => `--flows ${files.join(',')} --shard ${i}/${n} --retries 0 --repeat ${repeat}`,
  },
}

/**
 * What a pull request's burn-in runs: `changed` are its added or edited files [{path, added}], `tests` the suite's test
 * files (name → text). New tests come first, and what doesn't fit in the jobs is left out, with why.
 */
export function pick(suite, changed, tests) {
  const inDir = changed.filter(({ path }) => path.startsWith(`${suite.dir}/`)).map((c) => ({ ...c, file: c.path.slice(suite.dir.length + 1) }))
  // Test file → whether the pull request adds it.
  const picked = new Map(inDir.filter((c) => tests.has(c.file)).map(({ file, added }) => [file, added]))
  const leftOut = []
  for (const { file } of inDir.filter((c) => !tests.has(c.file))) {
    const users = [...tests].filter(([, text]) => names(text, file)).map(([name]) => name)
    if (!users.length) continue
    if (users.length > OWN_HELPER) leftOut.push({ file, why: `a helper ${users.length} tests share: the whole suite checks it` })
    else for (const user of users) if (!picked.has(user)) picked.set(user, false)
  }
  const run = []
  let weight = 0
  for (const [file] of [...picked].sort(([a, aAdded], [b, bAdded]) => bAdded - aAdded || a.localeCompare(b))) {
    mustBeNamed(suite.dir, file)
    const why = suite.skip(tests.get(file))
    const own = suite.weight(tests.get(file))
    if (why) leftOut.push({ file, why })
    else if (weight + own > suite.perJob * suite.maxJobs) leftOut.push({ file, why: 'over the burn-in\'s limit: run it in a smaller pull request' })
    else {
      run.push(file)
      weight += own
    }
  }
  return { run, leftOut, jobs: Math.ceil(weight / suite.perJob) }
}

/** Whether a test's text names the helper `file` (an import may leave its extension out). */
function names(text, file) {
  const stem = basename(file).replace(/\.tsx?$/, '').replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return new RegExp(`(^|[^\\w.-])${stem}(?![\\w-])`, 'm').test(text)
}

/** The job matrix: the suite's shards (each one's arguments), then the burn-in's jobs. */
export function jobs(suite, shards, plan) {
  const list = (n, entry) => Array.from({ length: n }, (_, at) => entry(at + 1))
  return [
    ...shards.map((args, at) => ({ name: `${at + 1} of ${shards.length}`, id: String(at + 1), args, burnIn: false })),
    ...list(plan?.jobs ?? 0, (i) => ({ name: `burn-in ${i} of ${plan.jobs}`, id: `burn-in-${i}`, args: suite.burnIn(plan.run, i, plan.jobs, suite.repeat), burnIn: true })),
  ]
}

/** The plan for the job summary; nothing when the pull request touched no test. */
export function markdown(suite, plan) {
  if (!plan.run.length && !plan.leftOut.length) return ''
  // A name outside NAME can only be a helper's: shown as code, without what would end it.
  const code = (file) => `\`${`${suite.dir}/${file}`.replace(/[`\r\n|]/g, '?')}\``
  return [
    `### Burn-in: ${plan.run.length ? `${plan.run.length} changed test file${plan.run.length === 1 ? '' : 's'}, ${suite.repeat} times each, no retry` : 'nothing to run'}`,
    ...plan.run.map((file) => `- ${code(file)}`),
    ...(plan.leftOut.length ? ['', '**Not burned in:**', ...plan.leftOut.map(({ file, why }) => `- ${code(file)}: ${why}`)] : []),
    '',
  ].join('\n')
}

/** The files the pull request adds or edits; a deleted one has nothing to run. */
function changedFiles(dir) {
  const fields = execFileSync('git', ['diff', '--name-status', '-z', '--no-renames', '--diff-filter=AM', 'HEAD^1', 'HEAD', '--', dir], { encoding: 'utf8' }).split('\0')
  return Array.from({ length: Math.floor(fields.length / 2) }, (_, i) => ({ path: fields[i * 2 + 1], added: fields[i * 2] === 'A' }))
}

function main() {
  const { values, positionals: [name] } = parseArgs({ allowPositionals: true, options: { shards: { type: 'string' }, times: { type: 'string' }, 'burn-in': { type: 'boolean' }, flows: { type: 'string' } } })
  const suite = Object.hasOwn(SUITES, name ?? '') ? SUITES[name] : null
  const shards = Number(values.shards)
  const chosen = values.flows?.split(',').filter(Boolean)
  if (!suite || (chosen ? name !== 'android' : !Number.isInteger(shards) || shards < 1)) throw new Error('Usage: node tools/ci-burn-in.mjs desktop|android|ios --shards <n> | android --flows <file>.yaml[,…] [--times <times.json>] [--burn-in]')
  let plan = null
  if (values['burn-in']) {
    const tests = new Map(readdirSync(suite.dir).filter((f) => f.endsWith(suite.ending)).map((f) => [f, readFileSync(join(suite.dir, f), 'utf8')]))
    plan = pick(suite, changedFiles(suite.dir), tests)
    const summary = markdown(suite, plan)
    console.log(summary || 'No test changed: no burn-in.')
    if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary)
  }
  const runs = readRuns(values.times)
  const output = `jobs=${JSON.stringify(jobs(suite, chosen ? chosenShards(chosen, runs) : suite.shards(shards, runs), plan))}\n`
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, output)
  else process.stdout.write(output)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
