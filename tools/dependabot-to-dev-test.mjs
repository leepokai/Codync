// Self-check for the to-dev job of .github/workflows/pr-validation.yml: node tools/dependabot-to-dev-test.mjs
// Runs the job's own condition and steps (read from the file, so the test can't drift from them) against a fake gh.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'

const repository = 'o/r'
/** An expression of the workflow, evaluated for a pull request Dependabot opened on main; `pull` changes its fields. */
const evaluate = (expression, pull) => new Function('github', `return ${expression}`)({
  token: 't',
  repository,
  event: {
    repository: { default_branch: 'main' },
    pull_request: { number: 7, base: { ref: 'main' }, user: { login: 'dependabot[bot]', type: 'Bot' }, head: { sha: 'abc', repo: { full_name: repository } }, ...pull },
  },
})

const workflow = readFileSync(new URL('../.github/workflows/pr-validation.yml', import.meta.url), 'utf8')
const job = workflow.split(/^ {2}(?=[\w-]+:\n)/m).find((part) => part.startsWith('to-dev:\n'))
const condition = job.match(/ {4}if: >-\n((?: {6}.*\n)+)/)[1]
const steps = job.split(/^ {6}- /m).slice(1).map((step) => ({
  env: Object.fromEntries([...step.matchAll(/^ {10}(\w+): \$\{\{ (.+) \}\}$/gm)].map(([, name, expression]) => [name, evaluate(expression)])),
  script: step.match(/^ {8}run: (?:\|\n)?(.+\n(?: {10}.+\n)*)/m)[1],
}))

assert.ok(evaluate(condition), "Dependabot's own into main")
assert.ok(!evaluate(condition, { base: { ref: 'dev' } }), "Dependabot's into dev")
assert.ok(!evaluate(condition, { user: { login: 'someone', type: 'User' } }), 'a release or any other pull request into main')

// Answers the calls the steps make from $RUNS, and writes each change they ask for in $CHANGES. GitHub won't cancel a run
// that has a `refused`: its status when the job looks at it again.
const GH = String.raw`#!/usr/bin/env node
const { execFileSync } = require('node:child_process')
const { appendFileSync } = require('node:fs')
const args = process.argv.slice(2)
const option = (name) => args[args.indexOf(name) + 1]
const url = new URL(args.find((arg) => arg.startsWith('repos/')), 'https://api.github.com')
if (args.includes('--method')) appendFileSync(process.env.CHANGES, option('--method') + ' ' + url.pathname + '\n')
const answer = (json) => process.stdout.write(execFileSync('jq', ['-r', option('--jq')], { input: JSON.stringify(json) }))
const runs = JSON.parse(process.env.RUNS)
const [, id, cancel] = url.pathname.match(/\/actions\/runs\/(\d+)(\/cancel)?$/) ?? []
const run = runs.find((one) => String(one.id) === id)
if (args.includes('PATCH')) answer({ number: 7, base: { ref: option('-f').slice('base='.length) } })
else if (cancel) process.exitCode = run.refused ? 1 : 0
else if (run) answer({ status: run.refused })
else answer({ workflow_runs: runs.filter((one) => ['head_sha', 'event'].every((key) => one[key] === url.searchParams.get(key))) })
`

/** Runs the job with `runs` on GitHub: how it ends, what it prints and the changes it asks for, in order. */
function toDev(runs) {
  const fake = mkdtempSync(join(tmpdir(), 'codync-to-dev-'))
  const changes = join(fake, 'changes')
  try {
    writeFileSync(join(fake, 'gh'), GH, { mode: 0o755 })
    let status
    let output = ''
    for (const { env, script } of steps) {
      const step = spawnSync('bash', ['-e', '-c', script], {
        encoding: 'utf8',
        env: { ...process.env, ...env, GITHUB_REPOSITORY: repository, RUNS: JSON.stringify(runs), CHANGES: changes, PATH: `${fake}:${process.env.PATH}` },
      })
      status = step.status
      output += step.stdout + step.stderr
      if (status !== 0) break
    }
    return { status, output, changes: readFileSync(changes, 'utf8').trim().split('\n') }
  } finally {
    rmSync(fake, { recursive: true, force: true })
  }
}
const run = (id, status, more) => ({ id, status, head_sha: 'abc', event: 'pull_request', ...more })
const moveThenCancel = (...ids) => [`PATCH /repos/${repository}/pulls/7`, ...ids.map((id) => `POST /repos/${repository}/actions/runs/${id}/cancel`)]

const moved = toDev([
  run(1, 'completed'), run(2, 'in_progress'), run(3, 'queued'), run(4, 'in_progress', { refused: 'completed' }),
  run(5, 'queued', { head_sha: 'def' }), run(6, 'in_progress', { event: 'pull_request_target' }),
])
assert.equal(moved.status, 0, moved.output)
assert.match(moved.output, /#7 now targets dev/)
assert.deepEqual(moved.changes, moveThenCancel(2, 3, 4), "moved first, then only what opening it started stops: not a finished run, another commit's, nor this job's own")

assert.equal(toDev([]).status, 0, 'nothing running is fine')

const refused = toDev([run(1, 'in_progress', { refused: 'in_progress' }), run(2, 'queued')])
assert.equal(refused.status, 1, 'a run GitHub will not cancel turns the job red')
assert.match(refused.output, /still running for main: 1\n/)
assert.deepEqual(refused.changes, moveThenCancel(1, 2), 'the others are cancelled all the same')

console.log('dependabot-to-dev: ok')
