#!/usr/bin/env node
// Proves a `fix:` pull request's tests: they pass with the fix, and fail once every file that isn't a test is put
// back as the base has it. Rules: docs/guides/test-stack/ci-jobs.md#the-prove-check.
//   node <base's copy>/pr-prove.mjs plan <repo>   which toolchains the run needs, to $GITHUB_OUTPUT
//   node <base's copy>/pr-prove.mjs run <repo>    both runs; the report to stdout and $GITHUB_STEP_SUMMARY
// <repo> is checked out at the pull request's merge commit (HEAD^1 is the base), and is rewritten by `run`.
// .github/workflows/prove.yml runs the base's copy of this file, so a pull request can't edit what judges it.
// PR_BODY may carry `Prove: N/A: <why>`, which lets a fix that can't be proven pass with that reason shown.
import { execFileSync, spawnSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { appendFileSync, existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, posix } from 'node:path'
import { fileURLToPath } from 'node:url'
import { RULES } from './after-code-change/plan.mjs'

const TOOLS = dirname(fileURLToPath(import.meta.url))
// Files the tests need that the shared classifier doesn't count as unit tests.
const SUPPORT = /^(cloud|relay|private-relay|discord)\/test\/|^apps\/desktop\/src\/shared\/test-support\/|^tools\/.*-test\.(mjs|py)$/
// The classifier's own unit-test pattern, not `classify`: an earlier rule (desktop main, the wire) would hide a test.
const UNIT = RULES.find((r) => r.area === 'unit-tests').test
const isTest = (path) => UNIT.test(path) || SUPPORT.test(path)
const DOCS = /^docs\/|\.mdx?$/

// A compile or load error is not a failing test: nothing ran against the old code.
const JS_BROKEN = /ERR_MODULE_NOT_FOUND|ERR_UNSUPPORTED_DIR_IMPORT|SyntaxError: |Cannot find (module|package)|Failed to (resolve import|load url)/
const RUNNERS = {
  // `ran`: a test behind another OS's cfg is filtered out, and cargo still exits 0.
  rust: { broken: /could not compile|^error(\[E\d+\])?: /m, failed: /^test .+ \.\.\. FAILED$/m, ran: /^test result: \w+\. [1-9]/m },
  android: { broken: /Compilation (failed|error)|^e: /m, failed: / > .+ FAILED$/m },
  desktop: { broken: JS_BROKEN },
  cloud: { broken: JS_BROKEN, failed: /AssertionError|^\s*×/m },
  node: { broken: JS_BROKEN },
  python: { broken: /(ImportError|ModuleNotFoundError|SyntaxError|NameError|AttributeError): / },
}

/** The names of the test functions in a Rust source. */
export const rustTests = (source) =>
  [...source.matchAll(/#\[(?:\w+::)?test(?:\([^\]]*\))?\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)/g)].map((m) => m[1])

const INLINE = /^#\[cfg\(test\)\]\n(pub(\([^)]*\))? )?mod \w+ \{$/m

/** `base` with the test module at the end of `head` in place of its own, or null when `head` has none. */
export const withInlineTests = (base, head) => {
  const at = head.search(INLINE)
  // Only a module that runs to the end of the file: code after it would bring the fix back with it.
  const tail = head.slice(at).trimEnd()
  if (at < 0 || tail.search(/^\}$/m) !== tail.length - 1) return null
  const own = base.search(INLINE)
  return (own < 0 ? `${base}\n` : base.slice(0, own)) + head.slice(at)
}

/** The test run one changed file belongs to: {runner, dir, target, name}, or null when no runner here takes it. */
export const testRun = (path, read, exists) => {
  let m
  if ((m = path.match(/^apps\/desktop\/((src|tools)\/.+\.test\.(ts|mjs)|e2e\/[^/]+\.test\.ts)$/))) return { runner: 'desktop', dir: 'apps/desktop', name: m[1] }
  // The tests that draw the app's screens run only with a folder for the pictures (tools/ui-screenshots): asked for them
  // here, Gradle finds no test and fails.
  if (/^apps\/android\/app\/src\/test\/.+\/screenshots\//.test(path)) return null
  if ((m = path.match(/^apps\/android\/(core|design|app)\/src\/test\/.+?([^/]+)\.kt$/))) {
    return { runner: 'android', dir: 'apps/android', target: m[1] === 'core' ? ':core:test' : `:${m[1]}:testDebugUnitTest`, name: `*${m[2]}` }
  }
  if ((m = path.match(/^cloud\/(test\/[^/]+\.test\.ts)$/))) return { runner: 'cloud', dir: 'cloud', name: m[1] }
  if ((m = path.match(/^(relay|private-relay|discord)\/(test\/[^/]+\.test\.ts)$/))) return { runner: 'node', dir: m[1], name: m[2] }
  if (/^tools\/.*-test\.mjs$/.test(path)) return { runner: 'node', dir: '.', name: path }
  if (/^tools\/.*-test\.py$/.test(path)) return { runner: 'python', dir: '.', name: path }
  if (!/^host\/.*\.rs$/.test(path)) return null
  const names = rustTests(read(path))
  if (!names.length) return null
  let crate = posix.dirname(path)
  while (!exists(`${crate}/Cargo.toml`)) crate = posix.dirname(crate)
  const rest = path.slice(crate.length + 1)
  const integration = rest.match(/^tests\/([^/]+?)(\.rs$|\/)/)
  const target = integration ? `--test ${integration[1]}` : exists(`${crate}/src/lib.rs`) ? '--lib' : '--bins'
  return { runner: 'rust', dir: 'host', target: `--manifest-path ${posix.relative('host', crate) || '.'}/Cargo.toml ${target}`, names }
}

/** One command per runner, folder and target. */
export const commands = (runs) => {
  const groups = new Map()
  for (const run of runs) {
    // Plain node runs one file per process.
    const key = `${run.runner} ${run.dir} ${run.target ?? ''} ${['node', 'python'].includes(run.runner) ? run.name : ''}`
    const group = groups.get(key) ?? { ...run, names: [] }
    group.names.push(...(run.names ?? [run.name]))
    groups.set(key, group)
  }
  return [...groups.values()].map((g) => ({ runner: g.runner, dir: g.dir, title: `${g.runner}: ${[...new Set(g.names)].join(', ')}`, argv: argv(g) }))
}

const argv = ({ runner, target, names }) => {
  const isolated = ['node', join(TOOLS, 'temp-home.mjs')]
  switch (runner) {
    case 'rust': return [...isolated, 'cargo', 'test', ...target.split(' '), '--', ...new Set(names)]
    case 'desktop': return [...isolated, 'node', '--import', join(TOOLS, 'temp-home-guard.mjs'), '--test', '--experimental-strip-types', ...names]
    case 'android': return ['./gradlew', target, ...names.flatMap((n) => ['--tests', n])]
    case 'cloud': return ['npx', 'vitest', 'run', '--reporter=verbose', ...names]
    case 'python': return ['python3', ...names]
    default: return ['node', '--experimental-strip-types', '--no-warnings', ...names]
  }
}

/** What one run of one command says: passed, failed (a test ran and failed), broken (nothing to go by) or none (no test ran). */
export const outcome = (runner, status, output) => {
  const { broken, failed, ran } = RUNNERS[runner]
  if (status === 0) return !ran || ran.test(output) ? 'passed' : 'none'
  // Cargo, gradle and vitest name each failing test, and print `error:` lines beside them: the name wins, and
  // without one nothing ran.
  if (failed?.test(output)) return 'failed'
  return broken.test(output) || failed ? 'broken' : 'failed'
}

/** The verdict from each command's {with, without} outcomes: proven, not_proven, broken_with_fix or unprovable. */
export const verdict = (all) => {
  const results = all.filter((r) => r.with !== 'none')
  if (results.some((r) => r.with !== 'passed')) return 'broken_with_fix'
  if (results.some((r) => r.without === 'failed')) return 'proven'
  return results.length && results.every((r) => r.without === 'passed') ? 'not_proven' : 'unprovable'
}

/** The reason on the body's `Prove: N/A: <why>` line, outside HTML comments; or on another check's line of that form (user-docs.mjs). */
export const waiver = (body, check = 'Prove') =>
  String(body ?? '').replace(/<!--[\s\S]*?-->/g, '').match(new RegExp(String.raw`^[ \t]*(?:[-*][ \t]+)?${check}: N/A[:：][ \t]*(\S.*?)[ \t\r]*$`, 'm'))?.[1] ?? null

const TELLING = /FAILED|panicked|assert|left:|right:|expected|actual|not ok|^ok |✖|✔|×|✓|Error|^error|test result|^# (pass|fail)|^ℹ (pass|fail)|Tests? +\d/i

/** The pass and fail lines and failure messages of a run's output, or its tail when it has none. */
export const telling = (output) => {
  const lines = output.replace(/\x1b\[[0-9;]*m/g, '').split(/\r?\n/)
  const hits = lines.filter((l) => TELLING.test(l))
  return (hits.length ? hits.slice(-60) : lines.slice(-30)).map((l) => l.slice(0, 300)).join('\n').replaceAll('~~~', '~ ~ ~')
}

const HEADLINES = {
  proven: '✅ Proven: the tests pass with the fix and fail without it. Read the failures below: they must show the bug.',
  not_proven: '❌ Not proven: the tests pass without the fix too, so they do not test it.',
  broken_with_fix: '❌ The tests do not pass with the fix.',
  unprovable: '⚠️ Cannot be proven automatically',
  nothing: 'Nothing to prove: only tests or docs changed.',
}

const git = (repo, ...args) => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8', maxBuffer: 64 << 20 })

const changes = (repo) => {
  const fields = git(repo, 'diff', '--no-renames', '--name-status', '-z', 'HEAD^1', 'HEAD').split('\0')
  const out = []
  for (let i = 0; i + 1 < fields.length; i += 2) out.push({ status: fields[i], path: fields[i + 1] })
  return out
}

/** What to run and what to put back for the second run. */
const scan = (repo) => {
  const read = (path) => readFileSync(join(repo, path), 'utf8')
  const exists = (path) => existsSync(join(repo, path))
  const changed = changes(repo)
  const runs = []
  const restore = []
  for (const { status, path } of changed) {
    if (isTest(path)) {
      const run = status !== 'D' && testRun(path, read, exists)
      if (run) runs.push(run)
      continue
    }
    // A Rust file holds its own unit tests: they stay while the code around them goes back.
    const inline = status === 'M' && /^host\/(crates\/[^/]+\/)?src\/.*\.rs$/.test(path)
      ? withInlineTests(git(repo, 'show', `HEAD^1:${path}`), read(path))
      : null
    const tested = inline && git(repo, 'show', `HEAD^1:${path}`) !== inline
    if (tested) runs.push(...[testRun(path, read, exists)].filter(Boolean))
    restore.push({ status, path, content: tested ? inline : null })
  }
  // A change to nothing but a file's own test module puts nothing back: there is no fix to take away.
  const code = restore.some((r) => !DOCS.test(r.path) && (r.content === null || r.content !== read(r.path)))
  return { runs, restore, code }
}

// The commands run the pull request's code: it gets no way to the job's summary, outputs or environment files.
const childEnv = () => Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(GITHUB_(STEP_SUMMARY|OUTPUT|ENV|PATH|STATE)|PR_BODY)$/.test(k)))

const execute = (repo, { runner, dir, argv: [cmd, ...args] }) => {
  const run = spawnSync(cmd, args, { cwd: join(repo, dir), encoding: 'utf8', maxBuffer: 256 << 20, env: childEnv() })
  const output = `${run.stdout ?? ''}${run.stderr ?? ''}${run.error ? `\n${run.error.message}` : ''}`
  return { result: outcome(runner, run.status, output), output }
}

const putBack = (repo, restore) => {
  for (const { status, path, content } of restore) {
    if (content !== null) writeFileSync(join(repo, path), content)
    else if (status === 'A') rmSync(join(repo, path))
    else git(repo, 'checkout', 'HEAD^1', '--', path)
  }
}

/** The npm folders among the runs whose dependencies the second run changes. */
export const reinstall = (runs, restore) =>
  [...new Set(runs.map((r) => r.dir))].filter((dir) => restore.some((r) => r.path === `${dir}/package.json` || r.path === `${dir}/package-lock.json`))

const block = (title, text) => `${title}\n\n~~~text\n${text}\n~~~\n`

/** Both runs: {state, report}. */
const prove = (repo) => {
  const { runs, restore, code } = scan(repo)
  if (!code) return { state: 'nothing', report: '' }
  const list = commands(runs)
  if (!list.length) return { state: 'unprovable', report: 'No test this check can run changed (iOS, UI-only and end-to-end tests are not run here).\n' }
  const first = list.map((c) => execute(repo, c))
  putBack(repo, restore)
  // Cargo and gradle rebuild from what is there; npm runs whatever is installed.
  const failed = new Map(reinstall(list, restore).flatMap((dir) => {
    const run = spawnSync('npm', ['ci'], { cwd: join(repo, dir), encoding: 'utf8', maxBuffer: 64 << 20, env: childEnv() })
    return run.status === 0 ? [] : [[dir, `npm ci with the base's dependencies failed:\n${run.stderr ?? run.error?.message}`]]
  }))
  const second = list.map((c, i) => {
    if (first[i].result !== 'passed') return { result: 'broken', output: '' }
    return failed.has(c.dir) ? { result: 'broken', output: failed.get(c.dir) } : execute(repo, c)
  })
  const report = list.map((c, i) => {
    return [`### ${c.title} (in \`${c.dir}\`)`, block(`With the fix: **${first[i].result}**`, telling(first[i].output)),
      second[i].output ? block(`Without the fix: **${second[i].result}**`, telling(second[i].output)) : ''].join('\n\n')
  }).join('\n')
  return { state: verdict(list.map((_, i) => ({ with: first[i].result, without: second[i].result }))), report }
}

const emit = (name, value) => process.env.GITHUB_OUTPUT && appendFileSync(process.env.GITHUB_OUTPUT, `${name}=${value}\n`)

const main = ([mode, repo]) => {
  if (mode === 'plan') {
    const { runs, code } = scan(repo)
    const used = new Set(code ? runs.map((r) => r.runner) : [])
    for (const runner of ['rust', 'desktop', 'android', 'cloud']) emit(runner, used.has(runner))
    emit('workers', runs.filter((r) => r.runner === 'node' && r.dir !== '.').map((r) => r.dir).join(' '))
    return 0
  }
  if (mode !== 'run') throw new Error('usage: pr-prove.mjs plan|run <repo>')
  const { state, report } = prove(repo)
  const why = state === 'unprovable' ? waiver(process.env.PR_BODY) : null
  const hint = state === 'unprovable' && !why ? '\n\nWrite a test that fails without the fix, or add a line `Prove: N/A: <why>` to the pull request\'s description.' : ''
  const headline = why ? `${HEADLINES.unprovable}; the author's reason: ${why.replace(/[<>`]/g, '')}` : `${HEADLINES[state]}${hint}`
  const text = `## Prove\n\n${headline}\n\n${report}`.slice(0, 500_000)
  // The output is the pull request's: workflow commands stay off while it is printed.
  const stop = randomUUID()
  console.log(`::stop-commands::${stop}\n${text}\n::${stop}::`)
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, text)
  emit('proven', state === 'proven')
  return state === 'proven' || state === 'nothing' || why ? 0 : 1
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) process.exit(main(process.argv.slice(2)))
