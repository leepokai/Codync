#!/usr/bin/env node
// node tools/pr-prove-test.mjs: the prove check's parsing, and both runs on scratch repositories.
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { commands, outcome, reinstall, rustTests, testRun, verdict, waiver, withInlineTests } from './pr-prove.mjs'

const source = `fn a() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn keeps_order() {}\n    #[tokio::test(flavor = "multi_thread")]\n    #[ignore]\n    async fn times_out() {}\n}\n`
assert.deepEqual(rustTests(source), ['keeps_order', 'times_out'])
assert.equal(withInlineTests('fn old() {}\n', source), `fn old() {}\n\n${source.slice(source.indexOf('#[cfg'))}`)
assert.equal(withInlineTests('fn old() {}\n#[cfg(test)]\nmod tests {\n}\n', source), `fn old() {}\n${source.slice(source.indexOf('#[cfg'))}`)
assert.equal(withInlineTests('a', 'b'), null)
assert.equal(withInlineTests('fn old() {}\n', `${source}fn fixed() {}\n`), null, 'code after the module')
assert.ok(withInlineTests('a\n', source.replace('mod tests', 'pub(crate) mod tests')))

const files = new Set(['host/Cargo.toml', 'host/src/lib.rs', 'host/crates/agent/Cargo.toml', 'host/crates/agent/src/lib.rs'])
const run = (path) => testRun(path, () => source, (p) => files.has(p))
assert.equal(run('host/src/chat/group/tests.rs').target, '--manifest-path ./Cargo.toml --lib')
assert.equal(run('host/tests/work_e2e.rs').target, '--manifest-path ./Cargo.toml --test work_e2e')
assert.equal(run('host/crates/agent/src/acp/tests.rs').target, '--manifest-path crates/agent/Cargo.toml --lib')
assert.equal(run('apps/android/core/src/test/kotlin/com/codync/WorkTest.kt').target, ':core:test')
assert.equal(run('apps/android/app/src/test/kotlin/com/codync/android/WorkTest.kt').target, ':app:testDebugUnitTest')
assert.equal(run('apps/android/app/src/test/kotlin/com/codync/android/screenshots/ChatScreens.kt'), null)
assert.equal(run('apps/ios/Kit/Tests/CodyncKitTests/WorkTests.swift'), null)
assert.equal(run('host/tests/fixtures/work_agent.py'), null)
assert.equal(run('apps/desktop/e2e/fixture-command.test.ts').name, 'e2e/fixture-command.test.ts')
assert.equal(run('apps/desktop/e2e/work.spec.ts'), null)
assert.deepEqual(reinstall([{ dir: 'cloud' }, { dir: 'apps/desktop' }], [{ path: 'cloud/package-lock.json' }]), ['cloud'])
assert.equal(commands([run('apps/desktop/src/shared/a.test.ts'), run('apps/desktop/src/shared/b.test.ts')]).length, 1)

assert.equal(outcome('rust', 101, 'error[E0425]: cannot find function\nerror: could not compile `codync-host`'), 'broken')
assert.equal(outcome('rust', 0, 'test result: ok. 0 passed; 0 failed'), 'none')
assert.equal(outcome('rust', 0, 'test result: ok. 5 passed; 0 failed'), 'passed')
assert.equal(verdict([{ with: 'none', without: 'broken' }]), 'unprovable')
assert.equal(outcome('rust', 101, 'test a::keeps_order ... FAILED\nerror: test failed, to rerun pass `--lib`'), 'failed')
assert.equal(outcome('desktop', 1, "SyntaxError: The requested module does not provide an export named 'x'"), 'broken')
assert.equal(outcome('desktop', 1, 'AssertionError [ERR_ASSERTION]: 1 !== 2'), 'failed')
assert.equal(verdict([{ with: 'passed', without: 'failed' }, { with: 'passed', without: 'broken' }]), 'proven')
assert.equal(verdict([{ with: 'passed', without: 'passed' }]), 'not_proven')
assert.equal(verdict([{ with: 'passed', without: 'broken' }]), 'unprovable')
assert.equal(verdict([{ with: 'failed', without: 'broken' }]), 'broken_with_fix')
assert.equal(waiver('## Notes\r\n- Prove: N/A: only the layout changes\r\n'), 'only the layout changes')
assert.equal(waiver('<!-- Prove: N/A: <why> -->\nProve: N/A:\n'), null)
assert.equal(waiver('Manual: N/A: only a typo\nProve: N/A: only the layout changes'), 'only the layout changes')
assert.equal(waiver('Prove: N/A: only the layout changes\nManual: N/A: only a typo', 'Manual'), 'only a typo')

// A git hook runs this with GIT_DIR, GIT_INDEX_FILE and friends pointing at the real repository: without clearing
// them, the scratch repositories' init and commits, and pr-prove.mjs's checkouts, would land there.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

// Both runs, on a repository whose HEAD^1 has the bug and whose HEAD fixes it.
const script = join(dirname(fileURLToPath(import.meta.url)), 'pr-prove.mjs')
const check = (test, { body = '', fix = 'export const two = () => 2\n' } = {}) => {
  const repo = mkdtempSync(join(tmpdir(), 'codync-prove-'))
  try {
    const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@invalid', '-c', 'core.hooksPath=/dev/null', ...args])
    const write = (path, text) => { mkdirSync(dirname(join(repo, path)), { recursive: true }); writeFileSync(join(repo, path), text) }
    git('init', '-q')
    write('tools/two.mjs', 'export const two = () => 1\n')
    git('add', '-A')
    git('commit', '-qm', 'base')
    write('tools/two.mjs', fix)
    write('tools/two-test.mjs', test)
    git('add', '-A')
    git('commit', '-qm', 'fix')
    const summary = join(repo, '.summary')
    const out = spawnSync('node', [script, 'run', repo], { encoding: 'utf8', env: { ...process.env, GITHUB_STEP_SUMMARY: summary, GITHUB_OUTPUT: join(repo, '.output'), PR_BODY: body } })
    return { status: out.status, summary: readFileSync(summary, 'utf8'), output: readFileSync(join(repo, '.output'), 'utf8') }
  } finally {
    rmSync(repo, { recursive: true, force: true })
  }
}

const real = "import assert from 'node:assert/strict'\nimport { two } from './two.mjs'\nassert.equal(two(), 2)\n"
let got = check(real)
assert.equal(got.status, 0, got.summary)
assert.match(got.summary, /✅ Proven[\s\S]*Without the fix: \*\*failed\*\*[\s\S]*AssertionError/)
assert.equal(got.output, 'proven=true\n')

got = check('process.exit(0)\n', { body: 'Prove: N/A: trust me' })
assert.equal(got.status, 1, 'a test that passes without the fix fails, whatever the description says')
assert.match(got.summary, /Not proven/)

const loads = "import { added } from './two.mjs'\nadded()\n"
const added = { fix: 'export const added = () => {}\n' }
got = check(loads, added)
assert.equal(got.status, 1, got.summary)
assert.match(got.summary, /Cannot be proven/)
got = check(loads, { ...added, body: 'Prove: N/A: new function' })
assert.equal(got.status, 0)
assert.match(got.summary, /the author's reason: new function/)
assert.equal(got.output, 'proven=false\n')

// A desktop main-process fix: its test is one, whatever tier the classifier gives the folder.
const scratch = mkdtempSync(join(tmpdir(), 'codync-prove-'))
try {
  const git = (...args) => execFileSync('git', ['-C', scratch, '-c', 'user.name=t', '-c', 'user.email=t@invalid', '-c', 'core.hooksPath=/dev/null', ...args])
  const write = (path, text) => { mkdirSync(dirname(join(scratch, path)), { recursive: true }); writeFileSync(join(scratch, path), text) }
  git('init', '-q')
  write('apps/desktop/src/main/channel/up.ts', 'export const up = false\n')
  git('add', '-A')
  git('commit', '-qm', 'base')
  write('apps/desktop/src/main/channel/up.ts', 'export const up = true\n')
  write('apps/desktop/src/main/channel/up.test.ts', "import assert from 'node:assert/strict'\nimport { up } from './up.ts'\nassert.equal(up, true)\n")
  git('add', '-A')
  git('commit', '-qm', 'fix')
  const out = spawnSync('node', [script, 'run', scratch], { encoding: 'utf8', env: { ...process.env, GITHUB_STEP_SUMMARY: '', GITHUB_OUTPUT: '' } })
  assert.equal(out.status, 0, out.stdout)
  assert.match(out.stdout, /✅ Proven/)
} finally {
  rmSync(scratch, { recursive: true, force: true })
}

const workflow = readFileSync(join(dirname(script), '../.github/workflows/prove.yml'), 'utf8')

// The workflow's copy of the base's script holds all of tools/: a script that starts importing another one still runs.
const runner = mkdtempSync(join(tmpdir(), 'codync-prove-'))
try {
  const repo = join(runner, 'repo')
  const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@invalid', '-c', 'core.hooksPath=/dev/null', ...args])
  const tools = ['pr-prove.mjs', 'after-code-change/plan.mjs', 'temp-home.mjs', 'temp-home-guard.mjs', 'imported-later.mjs']
  for (const name of tools) {
    mkdirSync(dirname(join(repo, 'tools', name)), { recursive: true })
    writeFileSync(join(repo, 'tools', name), '')
  }
  git('init', '-q')
  git('add', '-A')
  git('commit', '-qm', 'base')
  git('commit', '-q', '--allow-empty', '-m', 'fix')
  const step = workflow.match(/- name: The base's copy of the script.*\n {8}run: \|\n((?: {10}.*\n)+)/)[1]
  execFileSync('bash', ['-e', '-c', step], { cwd: repo, env: { ...process.env, RUNNER_TEMP: runner, GIT_CONFIG_GLOBAL: join(runner, 'gitconfig') } })
  assert.deepEqual(tools.filter((name) => !existsSync(join(runner, 'base/tools', name))), [], 'left out of the copy')
} finally {
  rmSync(runner, { recursive: true, force: true })
}

// The job's own condition, read as JavaScript: an edited description runs the tests again only when that can change the answer.
{
  const [, condition] = workflow.match(/\n {2}prove:\n {4}if: >-\n((?: {6}.*\n)+)/)
  const holds = new Function('github', 'startsWith', 'contains', `return Boolean(${condition.replace(/\.(?=[a-z])/g, '?.')})`)
  const runs = (event) => holds({ event }, (text, start) => (text ?? '').startsWith(start), (text, part) => (text ?? '').includes(part))
  const edited = (changes, pull_request = { title: 'fix: x', body: 'new evidence' }) => runs({ action: 'edited', changes, pull_request })
  for (const title of ['fix: x', 'fix(host): x', 'fix!: x']) assert.ok(runs({ action: 'synchronize', pull_request: { title, body: null } }), title)
  assert.ok(!runs({ action: 'opened', pull_request: { title: 'feat: x' } }), 'only a fix')
  assert.ok(!edited({ body: { from: 'old evidence' } }), 'the evidence alone')
  assert.ok(edited({ title: { from: 'feat: x' } }), 'a title')
  assert.ok(edited({ base: { ref: { from: 'main' } } }), 'a base')
  assert.ok(edited({ body: { from: '' } }, { title: 'fix: x', body: 'Prove: N/A: UI only' }), 'a waiver written')
  assert.ok(edited({ body: { from: 'Prove: N/A: UI only' } }), 'a waiver taken out')
  // A group for the whole workflow would let the run of an edit that skips the job cancel the one still going.
  assert.ok(!/^concurrency:/m.test(workflow) && /\n {4}concurrency:\n {6}group: /.test(workflow), 'the job has the group')
}

console.log('pr-prove: ok')
