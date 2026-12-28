#!/usr/bin/env node
// Runs Android tests of this branch in the cloud and brings back what they found
// (docs/guides/test-stack/android-in-the-cloud.md): Android's place for a change developed on a Mac, where neither an
// emulator nor Gradle runs (android-here.mjs).
//
//   node tools/android-cloud.mjs --tags smoke,tasks                  the Maestro flows of these tags that CI can run
//   node tools/android-cloud.mjs --flows queue.yaml,tasks.yaml       these flows
//   node tools/android-cloud.mjs --instrumented ChatLayoutTest       instrumented tests: Class, Class#method, or all
//   node tools/android-cloud.mjs --gradle all                        android.yml's build, unit tests and lint, or
//   node tools/android-cloud.mjs --gradle ':app:testDebugUnitTest --tests *Roster*'     these Gradle tasks
//   node tools/android-cloud.mjs --all                               everything a pull request's final run has
//
// The first four go together in one run. It tests the pushed commit, so everything has to be committed and pushed. It
// starts .github/workflows/android-e2e.yml on the branch, waits, prints each job (how long it queued and ran) and each
// flow, and leaves screenshots and logs in build/android-cloud/<run>. Exit 0: all passed; 1: something failed.
//   --no-wait      prints the run's id and ends, to go on with other work meanwhile;
//   --run <id>     waits for that run and brings back its results.
// Waiting takes longer than a shell call may: python3 tools/run-long.py -- 'node tools/android-cloud.mjs …'.
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdirSync, readFileSync, readdirSync, realpathSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { flowsWith } from './maestro-flows.mjs'

const root = resolve(import.meta.dirname, '..')
const REPO = 'repos/leepokai/Codync/actions'
const WORKFLOW = 'android-e2e.yml'
const INSTRUMENTED = 'apps/android/app/src/androidTest'
const USAGE = 'Usage: node tools/android-cloud.mjs [--tags <tag>,…] [--flows <file>.yaml,…] [--instrumented all|<Class>,…] [--gradle all|\'<tasks>\'] | --all  [--no-wait]\n       node tools/android-cloud.mjs --run <id>'

const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
const gh = (...args) => JSON.parse(execFileSync('gh', ['api', '-H', 'X-GitHub-Api-Version: 2026-03-10', ...args], { encoding: 'utf8', maxBuffer: 64 << 20 }))
const list = (text = '') => text.split(',').map((part) => part.trim()).filter(Boolean)

/** The instrumented tests' classes in this checkout. */
const classes = () => readdirSync(join(root, INSTRUMENTED), { recursive: true }).filter((file) => file.endsWith('Test.kt')).map((file) => file.replace(/^.*[/\\]|\.kt$/g, ''))

/**
 * The workflow's inputs for what was asked, and the flows of those tags CI can't run (`leftOut`). A flow asked for by name
 * that CI can't run is an error, as is a name that isn't there: the run would only say so minutes later.
 */
export function choose({ tags, flows, instrumented, gradle, all }, known = { flows: flowsWith([], [], true), classes: classes() }) {
  const files = list(flows)
  const wantedTags = list(tags)
  const tests = list(instrumented)
  if (all ? files.length || wantedTags.length || tests.length || gradle : !files.length && !wantedTags.length && !tests.length && !gradle?.trim()) throw new Error(USAGE)
  const unknownTags = wantedTags.filter((tag) => !known.flows.some((flow) => flow.tags.includes(tag)))
  if (unknownTags.length) throw new Error(`No flow carries ${unknownTags.join(', ')}.`)
  const cannot = files.filter((file) => !known.flows.some((flow) => flow.file === file && !flow.notInCI))
  if (cannot.length) throw new Error(`CI can't run ${cannot.join(', ')}: not in apps/maestro, or its header says why (\`# maestro-run: not in CI: …\`).`)
  const missing = tests.filter((test) => test !== 'all' && !known.classes.includes(test.split('#')[0]))
  if (missing.length) throw new Error(`No instrumented test ${missing.join(', ')} in ${INSTRUMENTED}.`)
  const picked = known.flows.filter((flow) => files.includes(flow.file) || flow.tags.some((tag) => wantedTags.includes(tag)))
  const inputs = { flows: picked.filter((flow) => !flow.notInCI).map((flow) => flow.file).join(','), instrumented: tests.includes('all') ? 'all' : tests.join(','), gradle: gradle?.trim() ?? '' }
  // Without any input the workflow runs everything: tags whose flows CI can't run mustn't turn into that.
  if (!all && !Object.values(inputs).some(Boolean)) throw new Error(`CI can run no flow tagged ${wantedTags.join(', ')}: each one's header says why.`)
  return { inputs, leftOut: picked.filter((flow) => flow.notInCI).map((flow) => flow.file) }
}

/** The branch and commit to test: what GitHub has must be what is here. */
function pushed() {
  if (git('status', '--porcelain', '--untracked-files=no')) throw new Error('The cloud tests what is pushed, and this worktree has uncommitted changes: commit them first.')
  const branch = git('branch', '--show-current')
  if (!branch) throw new Error('No branch is checked out here: the cloud runs a branch.')
  const sha = git('rev-parse', 'HEAD')
  if (git('ls-remote', 'origin', `refs/heads/${branch}`).split(/\s/)[0] !== sha) throw new Error(`GitHub doesn't have ${sha.slice(0, 10)} on ${branch}: \`git push -u origin HEAD\` first.`)
  return { branch, sha }
}

/** Starts the run and returns its id. */
function start(inputs) {
  const { branch, sha } = pushed()
  const busy = gh(`${REPO}/workflows/${WORKFLOW}/runs?event=workflow_dispatch&head_sha=${sha}&per_page=20`).workflow_runs.find((run) => run.status !== 'completed')
  // A newer run cancels it, and on a commit a pull request has, a cancelled check holds the merge.
  if (busy) throw new Error(`Run ${busy.id} still tests this commit (${busy.html_url}): wait for it with --run ${busy.id}, or ask for all you need in one run.`)
  const given = Object.entries(inputs).filter(([, value]) => value).flatMap(([name, value]) => ['-f', `inputs[${name}]=${value}`])
  const { workflow_run_id: id, html_url: url } = gh('-X', 'POST', `${REPO}/workflows/${WORKFLOW}/dispatches`, '-f', `ref=${branch}`, ...given)
  console.log(`Started run ${id} on ${branch} at ${sha.slice(0, 10)}: ${url}`)
  return id
}

/** Waits for the run to end, by the one tool that waits for CI. */
function waitFor(id) {
  for (;;) {
    const { status, stdout, error } = spawnSync('python3', [join(root, 'tools/pr-gate.py'), '--run', String(id), '--watch'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] })
    if (error) throw error
    // 2: it still runs; 3: GitHub didn't answer, which the next try may.
    if (status === 0 || status === 1) return stdout.trim()
    if (status !== 2 && status !== 3) throw new Error(`pr-gate.py ended with ${status}: ${stdout}`)
    console.log(stdout.replace(/ rerun=.*/s, '').trim())
  }
}

/** Every flow's last outcome in the downloaded results (maestro-run.mjs --results), and whether it took a second try. */
export function flowResults(lines) {
  const flows = new Map()
  for (const { flow, ok, notRun } of lines) flows.set(flow, { flow, ok, notRun, flaky: ok && flows.has(flow) })
  return [...flows.values()]
}

const minutes = (from, to) => `${((Date.parse(to) - Date.parse(from)) / 60_000).toFixed(1)} min`

/** The report's lines: the jobs that ran, then the flows. */
export function report(jobs, flows) {
  const mark = { success: '✅', cancelled: '⚪' }
  const ran = jobs.filter((job) => job.conclusion !== 'skipped')
  return [
    ...ran.map((job) => `${mark[job.conclusion] ?? '❌'} ${job.name}: ${job.conclusion}, queued ${Math.round((Date.parse(job.started_at) - Date.parse(job.created_at)) / 1000)} s, ran ${minutes(job.started_at, job.completed_at)}`),
    ...flows.map(({ flow, ok, notRun, flaky }) => `   ${ok ? '✅' : '❌'} ${flow}${flaky ? ' (passed on its second try)' : notRun ? ` (not run: ${notRun})` : ''}`),
  ].join('\n')
}

/** Downloads what the run left, prints what it found, and says whether all of it passed. */
function bringBack(id, verdict) {
  const run = gh(`${REPO}/runs/${id}`)
  const { jobs } = gh(`${REPO}/runs/${id}/jobs?per_page=100`)
  const folder = join(root, 'build/android-cloud', String(id))
  rmSync(folder, { recursive: true, force: true })
  mkdirSync(folder, { recursive: true })
  // The builds stay there: 200 MB nobody reads. A run that failed before its phones left nothing to download.
  spawnSync('gh', ['run', 'download', String(id), '--repo', 'leepokai/Codync', '--dir', folder, ...['android-e2e-shard-*', 'android-e2e-results-*', 'android-e2e-instrumented'].flatMap((name) => ['--pattern', name])], { stdio: ['ignore', 'ignore', 'pipe'] })
  const results = readdirSync(folder, { recursive: true }).filter((file) => file.endsWith('maestro-results.jsonl')).flatMap((file) => readFileSync(join(folder, file), 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)))
  console.log(report(jobs, flowResults(results)))
  console.log(`Took ${minutes(run.run_started_at, run.updated_at)} on ${run.head_sha.slice(0, 10)}: ${run.html_url}`)
  if (readdirSync(folder).length) console.log(`Screenshots and logs: ${folder}`)
  // It names the failed jobs' log tails.
  if (run.conclusion !== 'success') console.log(verdict)
  return run.conclusion === 'success'
}

function main() {
  const text = { type: 'string' }
  const flag = { type: 'boolean' }
  const { values } = parseArgs({ options: { tags: text, flows: text, instrumented: text, gradle: text, run: text, all: flag, 'no-wait': flag } })
  if (values.run !== undefined && !/^\d+$/.test(values.run)) throw new Error(`--run is a run's id, not ${values.run}.`)
  let id = values.run
  if (!id) {
    const { inputs, leftOut } = choose(values)
    if (leftOut.length) console.log(`Left out, CI can't run them (each header says why): ${leftOut.join(', ')}`)
    id = start(inputs)
    if (values['no-wait']) return console.log(`Its results: python3 tools/run-long.py -- 'node tools/android-cloud.mjs --run ${id}'`)
  }
  if (!bringBack(id, waitFor(id))) process.exitCode = 1
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main()
  } catch (error) {
    console.error(error.stderr?.toString().trim() || error.message)
    process.exit(1)
  }
}
