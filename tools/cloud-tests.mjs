#!/usr/bin/env node
// Runs the tests no computer runs itself, the host's in Rust and Android's (android-here.mjs), in cloud CI before a
// branch's pull request, or between its reviews and its merge, and brings back what they found
// (docs/guides/test-stack/in-the-cloud.md). after-code-change/plan.mjs gives the command for a change.
//
//   node tools/cloud-tests.mjs --rust                              the host tests of what the branch changed
//   node tools/cloud-tests.mjs --tags smoke,tasks                  Android: the Maestro flows of these tags CI can run
//   node tools/cloud-tests.mjs --flows queue.yaml,tasks.yaml       these flows
//   node tools/cloud-tests.mjs --instrumented ChatLayoutTest       instrumented tests: Class, Class#method, or all
//   node tools/cloud-tests.mjs --gradle all                        android.yml's build, unit tests and lint, or
//   node tools/cloud-tests.mjs --gradle ':app:testDebugUnitTest --tests *Roster*'     these Gradle tasks
//   node tools/cloud-tests.mjs --pictures                          its screens before and after the branch's change
//   node tools/cloud-tests.mjs --text-fit                          the texts on its screens that don't fit
//   node tools/cloud-tests.mjs --all-android                       everything Android has on a pull request's final run
//
// They go together: one run for the host, one for Android, side by side. Each tests the pushed commit, so everything has
// to be committed and pushed. It waits for them, prints each job (how long it queued and ran) and each flow, and leaves
// screenshots and logs in build/cloud-tests/<run>. Exit 0: all passed; 1: something failed.
//   --no-wait          prints the runs' ids and ends, to go on with other work meanwhile;
//   --run <id>,<id>    waits for those runs and brings back their results.
// Waiting takes longer than a shell call may: python3 tools/run-long.py -- 'node tools/cloud-tests.mjs …'.
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { ANDROID_TESTS, forkPoint, instrumentedTests } from './after-code-change/plan.mjs'
import { flowsWith } from './maestro-flows.mjs'
import { headline, page } from './ui-screenshots/report.mjs'

const root = resolve(import.meta.dirname, '..')
const REPO = 'leepokai/Codync'
const ACTIONS = `repos/${REPO}/actions`
const USAGE = `Usage: node tools/cloud-tests.mjs [--rust] [--tags <tag>,…] [--flows <file>.yaml,…] [--instrumented all|<Class>,…] [--gradle all|'<tasks>'] [--pictures] [--text-fit] [--no-wait]
       node tools/cloud-tests.mjs [--rust] --all-android [--no-wait]
       node tools/cloud-tests.mjs --run <id>,…`
/** What a run leaves that is worth bringing back; the builds stay there: 200 MB nobody reads. */
const ARTIFACTS = ['android-e2e-shard-*', 'android-e2e-results-*', 'android-e2e-instrumented', 'android-screens']

const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
const gh = (...args) => JSON.parse(execFileSync('gh', ['api', '-H', 'X-GitHub-Api-Version: 2026-03-10', ...args], { encoding: 'utf8', maxBuffer: 64 << 20 }))
const list = (text = '') => text.split(',').map((part) => part.trim()).filter(Boolean)

/**
 * Android's inputs for what was asked, and the flows of those tags CI can't run (`leftOut`). A flow asked for by name
 * that CI can't run is an error, as is a name that isn't there: the run would only say so minutes later.
 */
function android({ tags, flows, instrumented, gradle, pictures, 'text-fit': textFit, 'all-android': all }, known) {
  const files = list(flows)
  const wantedTags = list(tags)
  const tests = list(instrumented)
  if (all && (files.length || wantedTags.length || tests.length || gradle || pictures || textFit)) throw new Error(USAGE)
  const unknownTags = wantedTags.filter((tag) => !known.flows.some((flow) => flow.tags.includes(tag)))
  if (unknownTags.length) throw new Error(`No flow carries ${unknownTags.join(', ')}.`)
  const cannot = files.filter((file) => !known.flows.some((flow) => flow.file === file && !flow.notInCI))
  if (cannot.length) throw new Error(`CI can't run ${cannot.join(', ')}: not in apps/maestro, or its header says why (\`# maestro-run: not in CI: …\`).`)
  const missing = tests.filter((test) => test !== 'all' && !known.classes.includes(test.split('#')[0]))
  if (missing.length) throw new Error(`No instrumented test ${missing.join(', ')} in ${ANDROID_TESTS}.`)
  const picked = known.flows.filter((flow) => files.includes(flow.file) || flow.tags.some((tag) => wantedTags.includes(tag)))
  const inputs = {
    flows: picked.filter((flow) => !flow.notInCI).map((flow) => flow.file).join(','),
    instrumented: tests.includes('all') ? 'all' : tests.join(','),
    gradle: gradle?.trim() ?? '',
    pictures: pictures ? known.since : '',
    'text-fit': textFit ? 'true' : '',
  }
  const asked = all || Object.values(inputs).some(Boolean)
  // Without any input the workflow runs everything: tags whose flows CI can't run mustn't turn into that.
  if (!asked && wantedTags.length) throw new Error(`CI can run no flow tagged ${wantedTags.join(', ')}: each one's header says why.`)
  return { inputs: asked ? inputs : null, leftOut: picked.filter((flow) => flow.notInCI).map((flow) => flow.file) }
}

/**
 * The runs that test what was asked, each a workflow and its inputs, and the flows CI can't run. `known` has the
 * checkout's flows and instrumented tests, and the commit the branch left `dev` at (`since`).
 */
export function choose(asked, known) {
  const { inputs, leftOut } = android(asked, known)
  const runs = [
    asked.rust && { workflow: 'host.yml', inputs: { since: known.since } },
    inputs && { workflow: 'android-e2e.yml', inputs },
  ].filter(Boolean)
  if (!runs.length) throw new Error(USAGE)
  return { runs, leftOut }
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

/** Starts the runs and returns their ids. */
function start(runs) {
  const { branch, sha } = pushed()
  for (const { workflow } of runs) {
    const busy = gh(`${ACTIONS}/workflows/${workflow}/runs?event=workflow_dispatch&head_sha=${sha}&per_page=20`).workflow_runs.find((run) => run.status !== 'completed')
    // A newer run cancels it, and on a commit a pull request has, a cancelled check holds the merge.
    if (busy) throw new Error(`Run ${busy.id} of ${workflow} still tests this commit (${busy.html_url}): wait for it with --run ${busy.id}, or ask for all you need at once.`)
  }
  return runs.map(({ workflow, inputs }) => {
    const given = Object.entries(inputs).filter(([, value]) => value).flatMap(([name, value]) => ['-f', `inputs[${name}]=${value}`])
    const { workflow_run_id: id, html_url: url } = gh('-X', 'POST', `${ACTIONS}/workflows/${workflow}/dispatches`, '-f', `ref=${branch}`, ...given)
    console.log(`Started run ${id} of ${workflow} on ${branch} at ${sha.slice(0, 10)}: ${url}`)
    return id
  })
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
  const run = gh(`${ACTIONS}/runs/${id}`)
  const { jobs } = gh(`${ACTIONS}/runs/${id}/jobs?per_page=100`)
  const folder = join(root, 'build/cloud-tests', String(id))
  rmSync(folder, { recursive: true, force: true })
  mkdirSync(folder, { recursive: true })
  // The host's run leaves nothing to download, nor does one that failed before its phones started.
  spawnSync('gh', ['run', 'download', String(id), '--repo', REPO, '--dir', folder, ...ARTIFACTS.flatMap((name) => ['--pattern', name])], { stdio: ['ignore', 'ignore', 'pipe'] })
  const results = readdirSync(folder, { recursive: true }).filter((file) => file.endsWith('maestro-results.jsonl')).flatMap((file) => readFileSync(join(folder, file), 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)))
  console.log(report(jobs, flowResults(results)))
  console.log(`${run.name} took ${minutes(run.run_started_at, run.updated_at)} on ${run.head_sha.slice(0, 10)}: ${run.html_url}`)
  const compared = join(folder, 'android-screens/android')
  if (existsSync(compared)) console.log(`${headline(JSON.parse(readFileSync(join(compared, 'report.json'), 'utf8')))}. ${page(compared, 'android')}`)
  if (readdirSync(folder).length) console.log(`Screenshots and logs: ${folder}`)
  else rmSync(folder, { recursive: true })
  // It names the failed jobs' log tails.
  if (run.conclusion !== 'success') console.log(verdict)
  return run.conclusion === 'success'
}

function main() {
  const text = { type: 'string' }
  const flag = { type: 'boolean' }
  const { values } = parseArgs({ options: { rust: flag, tags: text, flows: text, instrumented: text, gradle: text, pictures: flag, 'text-fit': flag, 'all-android': flag, run: text, 'no-wait': flag } })
  let ids = list(values.run)
  const wrong = ids.filter((id) => !/^\d+$/.test(id))
  if (wrong.length) throw new Error(`--run takes runs' ids, not ${wrong.join(', ')}.`)
  if (!ids.length) {
    const known = { flows: flowsWith([], [], true), classes: instrumentedTests(root), since: (values.rust || values.pictures) && forkPoint(root, 'origin/dev') }
    const { runs, leftOut } = choose(values, known)
    if (leftOut.length) console.log(`Left out, CI can't run them (each header says why): ${leftOut.join(', ')}`)
    ids = start(runs)
    if (values['no-wait']) return console.log(`Their results: python3 tools/run-long.py -- 'node tools/cloud-tests.mjs --run ${ids.join(',')}'`)
  }
  // Each by itself, so one that failed never hides what the others found.
  for (const id of ids) if (!bringBack(id, waitFor(id))) process.exitCode = 1
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main()
  } catch (error) {
    console.error(error.stderr?.toString().trim() || error.message)
    process.exit(1)
  }
}
