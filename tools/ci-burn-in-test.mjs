// Checks tools/ci-burn-in.mjs: which tests a pull request burns in, what it leaves out and says so, and the job matrix.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { SUITES, chosenShards, jobs, markdown, phoneShards, pick } from './ci-burn-in.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository: cleared, or the scratch one isn't used.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

const { desktop, android } = SUITES
const specs = (files) => new Map(Object.entries(files).map(([name, text]) => [`${name}.spec.ts`, text]))
const edit = (path, added = false) => ({ path, added })
const one = "test('x', async () => {})\n"

// Only the changed tests, new ones first; a file outside the suite's folder picks nothing.
const plain = pick(desktop, [edit('apps/desktop/e2e/b.spec.ts'), edit('apps/desktop/e2e/c.spec.ts', true), edit('apps/desktop/src/a.ts')], specs({ a: one, b: one, c: one }))
assert.deepEqual(plain, { run: ['c.spec.ts', 'b.spec.ts'], leftOut: [], jobs: 1 })
assert.deepEqual(pick(desktop, [edit('apps/desktop/src/a.ts')], specs({ a: one })), { run: [], leftOut: [], jobs: 0 })

// A helper of a few tests picks them; one many share, or a subflow of theirs, is named as left to the whole suite.
const helped = specs({ a: "import { x } from './phone.ts'\n", b: "import './sandbox'\n", c: "import './sandbox.ts'\n", d: "import './sandbox.ts'\n", e: "import './sandbox.ts'\n", f: "import './my-phone.ts'\n" })
assert.deepEqual(pick(desktop, [edit('apps/desktop/e2e/phone.ts')], helped).run, ['a.spec.ts'])
const shared = pick(desktop, [edit('apps/desktop/e2e/sandbox.ts')], helped)
assert.deepEqual(shared.run, [])
assert.match(markdown(desktop, shared), /nothing to run\n\n\*\*Not burned in:\*\*\n- `apps\/desktop\/e2e\/sandbox\.ts`: a helper 4 tests share/)
assert.deepEqual(pick(android, [edit('apps/maestro/queue.js')], new Map([['queue.yaml', '- runScript: queue.js\n'], ['a.yaml', '- runScript: a.js\n']])).run, ['queue.yaml'])

// A flow CI can't run is left out, and said so.
const cloud = pick(android, [edit('apps/maestro/cloud.yaml', true)], new Map([['cloud.yaml', '# maestro-run: not in CI: needs a key.\nappId: x\n---\n- launchApp\n']]))
assert.deepEqual([cloud.run, cloud.jobs], [[], 0])
assert.match(markdown(android, cloud), /`apps\/maestro\/cloud\.yaml`: not in CI/)

// A run of chosen flows takes only as many phones as its time needs, at most three, and none without flows.
assert.deepEqual(chosenShards([], []), [])
assert.equal(chosenShards(['queue.yaml'], []).length, 1)
const everyFlow = readdirSync(resolve(import.meta.dirname, '../apps/maestro')).filter((file) => file.endsWith('.yaml') && !/^# maestro-run: not in CI/m.test(readFileSync(resolve(import.meta.dirname, '../apps/maestro', file), 'utf8')))
assert.equal(chosenShards(everyFlow, []).length, 3)
assert.throws(() => chosenShards(['cloud-key.yaml', 'x$(id).yaml'], []), /Not a flow CI runs: "cloud-key\.yaml", "x\$\(id\)\.yaml"/)

// A long file fills several jobs (Playwright splits its repeats); past the limit the rest is listed, not dropped.
const long = specs({ work: one.repeat(33), z: one, big: one.repeat(40) })
const capped = pick(desktop, ['work', 'z', 'big'].map((n) => edit(`apps/desktop/e2e/${n}.spec.ts`)), long)
assert.deepEqual([capped.run, capped.jobs], [['big.spec.ts', 'z.spec.ts'], 4])
assert.match(markdown(desktop, capped), /`apps\/desktop\/e2e\/work\.spec\.ts`: over the burn-in's limit/)

// A name that could reach a shell stops the plan instead of running or being skipped in silence.
for (const name of ['a b', '$(id)', 'a;b', '-g', '../x']) {
  assert.throws(() => pick(desktop, [edit(`apps/desktop/e2e/${name}.spec.ts`)], specs({ [name]: one })), /name a test with letters/)
}

// The matrix: the suite's shards as ever, then the burn-in's.
assert.deepEqual(jobs(android, ['--flows a.yaml', '--flows b.yaml'], null).map((j) => [j.name, j.args, j.burnIn]), [['1 of 2', '--flows a.yaml', false], ['2 of 2', '--flows b.yaml', false]])
assert.deepEqual(desktop.shards(2), ['--shard=1/2', '--shard=2/2'])
const burn = jobs(desktop, desktop.shards(2), plain).at(-1)
assert.equal(burn.name, 'burn-in 1 of 1')
assert.match(burn.args, /^e2e\/c\.spec\.ts e2e\/b\.spec\.ts --repeat-each=10 --retries=0 .*--shard=1\/1$/)
assert.equal(jobs(android, android.shards(6, []), { run: ['a.yaml', 'b.yaml'], jobs: 1 }).at(-1).args, '--flows a.yaml,b.yaml --shard 1/1 --retries 0 --repeat 3')

// A phone's shards name every flow CI can run once each, and a name that could reach a shell stops them too.
const inShards = phoneShards(6, []).flatMap((args) => args.replace(/^--flows /, '').split(','))
const maestro = resolve(import.meta.dirname, '../apps/maestro')
const runnable = readdirSync(maestro).filter((f) => f.endsWith('.yaml') && !/^# maestro-run: not in CI\b/m.test(readFileSync(join(maestro, f), 'utf8')))
assert.deepEqual(inShards.toSorted(), runnable.toSorted())
assert.throws(() => phoneShards(2, [], [{ file: '$(id).yaml' }]), /name a test with letters/)

// End to end on a merge commit's diff: an edited and a new spec run, a deleted one doesn't.
const repo = mkdtempSync(join(tmpdir(), 'burn-in-'))
try {
  const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@invalid', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=/dev/null', ...args])
  const write = (name, text) => {
    mkdirSync(dirname(join(repo, name)), { recursive: true })
    writeFileSync(join(repo, name), text)
  }
  git('init', '-q')
  write('apps/desktop/e2e/gone.spec.ts', one)
  write('apps/desktop/e2e/edited.spec.ts', one)
  write('apps/desktop/e2e/same.spec.ts', one)
  git('add', '.')
  git('commit', '-qm', 'base')
  rmSync(join(repo, 'apps/desktop/e2e/gone.spec.ts'))
  write('apps/desktop/e2e/edited.spec.ts', `${one}// more\n`)
  write('apps/desktop/e2e/new.spec.ts', one)
  git('add', '-A')
  git('commit', '-qm', 'change')
  const out = join(repo, 'out')
  const summary = join(repo, 'summary')
  execFileSync(process.execPath, [resolve(import.meta.dirname, 'ci-burn-in.mjs'), 'desktop', '--shards', '2', '--burn-in'], { cwd: repo, env: { ...process.env, GITHUB_OUTPUT: out, GITHUB_STEP_SUMMARY: summary } })
  const planned = JSON.parse(readFileSync(out, 'utf8').replace(/^jobs=/, ''))
  assert.equal(planned.length, 3)
  assert.match(planned[2].args, /^e2e\/new\.spec\.ts e2e\/edited\.spec\.ts --repeat/)
  assert.match(readFileSync(summary, 'utf8'), /2 changed test files, 10 times each, no retry/)
} finally {
  rmSync(repo, { recursive: true, force: true })
}

console.log('ci-burn-in: ok')
