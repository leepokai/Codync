// Self-check for the to-dev job of .github/workflows/pr-validation.yml: node tools/dependabot-to-dev-test.mjs
// Runs the job's own condition and steps (read from the file, so the test can't drift from them) against a fake gh.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { delimiter, join } from 'node:path'
import { tmpdir } from 'node:os'

const workflow = readFileSync(new URL('../.github/workflows/pr-validation.yml', import.meta.url), 'utf8')
const job = workflow.split(/^ {2}(?=[\w-]+:\n)/m).find((part) => part.startsWith('to-dev:\n'))
const condition = job.match(/ {4}if: >-\n((?: {6}.*\n)+)/)[1]
const steps = job.split(/^ {6}- /m).slice(1).map((step) => ({
  env: [...step.matchAll(/^ {10}(\w+): \$\{\{ (.+) \}\}$/gm)].map(([, name, expression]) => [name, expression]),
  script: step.match(/^ {8}run: (?:\|\n((?: {10}.*(?:\n|$))+)|(.+))/m).slice(1).find(Boolean),
}))

const repository = 'o/r'
const event = (pull) => ({
  token: 't',
  repository,
  event: {
    repository: { default_branch: 'main' },
    pull_request: { number: 7, base: { ref: 'main' }, user: { login: 'dependabot[bot]', type: 'Bot' }, head: { sha: 'abc', repo: { full_name: repository } }, ...pull },
  },
})
const evaluate = (expression, github) => new Function('github', `return ${expression}`)(github)

const moves = (pull) => evaluate(condition, event(pull))
assert.ok(moves(), "Dependabot's own into main")
assert.ok(!moves({ base: { ref: 'dev' } }), "Dependabot's into dev")
assert.ok(!moves({ user: { login: 'someone', type: 'User' } }), 'a release or any other pull request into main')

// Answers the calls the steps make from the runs in runs.json, and writes each call down. `refuses`: GitHub won't cancel.
const GH = `#!/usr/bin/env node
const { appendFileSync, readFileSync, writeFileSync } = require('node:fs')
const { execFileSync } = require('node:child_process')
const args = process.argv.slice(2)
const file = process.env.FAKE + '/runs.json'
const runs = JSON.parse(readFileSync(file, 'utf8'))
const url = new URL(args.find((arg) => arg.startsWith('repos/')), 'https://api.github.com')
const method = args.includes('--method') ? args[args.indexOf('--method') + 1] : 'GET'
appendFileSync(process.env.FAKE + '/calls', method + ' ' + url.pathname + '\\n')
const [, id, cancel] = url.pathname.match(/^\\/repos\\/o\\/r\\/actions\\/runs(?:\\/(\\d+)(\\/cancel)?)?$/) ?? []
const run = runs.find((one) => String(one.id) === id)
let answer
if (method === 'PATCH') answer = { number: 7, base: { ref: args.find((arg) => arg.startsWith('base=')).slice(5) } }
else if (cancel) {
  run.status = run.endsMeanwhile || !run.refuses ? 'completed' : run.status
  writeFileSync(file, JSON.stringify(runs))
  if (run.endsMeanwhile || run.refuses) { console.error('gh: refused'); process.exit(1) }
} else if (run) answer = run
else answer = { workflow_runs: runs.filter((one) => ['head_sha', 'event'].every((key) => one[key] === url.searchParams.get(key))) }
if (answer) process.stdout.write(execFileSync('jq', ['-r', args[args.indexOf('--jq') + 1]], { input: JSON.stringify(answer), encoding: 'utf8' }))
`

/** The runs as the job leaves them, with its exit code, its output and the calls it made. */
function toDev(runs) {
  const fake = mkdtempSync(join(tmpdir(), 'codync-to-dev-'))
  try {
    writeFileSync(join(fake, 'gh'), GH)
    chmodSync(join(fake, 'gh'), 0o755)
    writeFileSync(join(fake, 'runs.json'), JSON.stringify(runs))
    const outputs = []
    for (const { env, script } of steps) {
      const values = Object.fromEntries(env.map(([name, expression]) => [name, String(evaluate(expression, event()))]))
      const { status, stdout, stderr } = spawnSync('bash', ['-e', '-c', script], {
        encoding: 'utf8',
        env: { ...process.env, ...values, FAKE: fake, GITHUB_REPOSITORY: repository, PATH: `${fake}${delimiter}${process.env.PATH}` },
      })
      outputs.push(stdout + stderr)
      if (status) return { status, output: outputs.join(''), after: JSON.parse(readFileSync(join(fake, 'runs.json'), 'utf8')) }
    }
    return {
      status: 0,
      output: outputs.join(''),
      after: JSON.parse(readFileSync(join(fake, 'runs.json'), 'utf8')),
      calls: readFileSync(join(fake, 'calls'), 'utf8').trim().split('\n'),
    }
  } finally {
    rmSync(fake, { recursive: true, force: true })
  }
}
const run = (id, status, more) => ({ id, status, head_sha: 'abc', event: 'pull_request', ...more })
const unfinished = ({ after }) => after.filter((one) => one.status !== 'completed').map((one) => one.id)

const moved = toDev([
  run(1, 'completed'), run(2, 'in_progress'), run(3, 'queued'), run(4, 'in_progress', { endsMeanwhile: true }),
  run(5, 'queued', { head_sha: 'def' }), run(6, 'in_progress', { event: 'pull_request_target' }),
])
assert.equal(moved.status, 0, moved.output)
assert.match(moved.output, /#7 now targets dev/)
assert.deepEqual(unfinished(moved), [5, 6], "only what opening it started stops: not another commit's runs, nor this job's own")
assert.ok(moved.calls.indexOf('PATCH /repos/o/r/pulls/7') < moved.calls.indexOf('POST /repos/o/r/actions/runs/2/cancel'), 'moved first')
assert.ok(!moved.calls.includes('POST /repos/o/r/actions/runs/1/cancel'), 'a finished run is left alone')

assert.equal(toDev([]).status, 0, 'nothing running is fine')

const refused = toDev([run(1, 'in_progress', { refuses: true }), run(2, 'queued')])
assert.equal(refused.status, 1, 'a run GitHub will not cancel turns the job red')
assert.match(refused.output, /still running for main: 1\n/)
assert.deepEqual(unfinished(refused), [1], 'the others are cancelled all the same')

console.log('dependabot-to-dev: ok')
