// Self-check for the after-code-change tier rules and test picking, and for the workflow's routing on each tier:
//   node tools/after-code-change/plan-test.mjs
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { changedFiles, classify, forkPoint, gitEnv, inventory, plan, RULES, versionOnly, words, LIGHT_LINES } from './plan.mjs'

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

// A Rust test module in its own folder under src/ is a unit test too, as `tests.rs` is: the prove check keeps it.
const unit = RULES.find((r) => r.area === 'unit-tests').test
for (const path of ['host/crates/memory/src/dream/tests/organize.rs', 'host/src/remote/channel/tests/accounts.rs', 'host/src/chat/group/tests.rs']) {
  check(unit.test(path), `${path} is a unit test`)
}
check(!unit.test('host/src/chat/group/mod.rs'), 'a module beside its tests is not a test')

const specs = ['smoke.spec.ts', 'connector-detail.spec.ts', 'connector-sign-in.spec.ts', 'thread-pr.spec.ts', 'find.spec.ts']
const flows = [
  { name: 'welcome.yaml', tags: ['smoke', 'onboarding'] },
  { name: 'connector-detail.yaml', tags: ['extensions'] },
  { name: 'thread-pr.yaml', tags: ['thread-pr'] },
  { name: 'remote-screen.yaml', tags: ['remote-screen'] },
]
// As on a Mac, whatever this test runs on: only a Mac walks the iPhone. The checks of another computer name it.
const run = (paths, extra = {}) =>
  plan({ files: paths.map((p) => (typeof p === 'string' ? { path: p, lines: 5 } : p)), specs, flows, os: 'darwin', ...extra })

check(words('apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx').join() === 'marketplace,connector,detail', 'words split a path')

// Light: nothing that runs in an app, or a small change in one area.
let p = run(['docs/guides/clean-code.md', '.github/workflows/ci.yml', 'tools/after-code-change/plan.mjs'])
check(p.tier === 'light' && !p.e2e.walk && p.subagents === 0, `docs/CI/tools are light with nothing to walk: ${p.tier}`)
p = run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx', 'apps/desktop/src/renderer/views/marketplace/connector.test.ts'])
check(p.tier === 'light', `a small view fix with its unit test is light: ${p.tier}`)
check(JSON.stringify(p.e2e.specs) === JSON.stringify(['connector-detail.spec.ts', 'connector-sign-in.spec.ts', 'smoke.spec.ts']), `it runs only the connector specs: ${p.e2e.specs}`)
p = run(['apps/desktop/src/renderer/components/Controls.tsx'])
check(p.tier === 'light' && !p.e2e.wholeSuite && p.e2e.specs.includes('smoke.spec.ts'), `a light change never runs the whole suite: ${p.e2e.specs}`)
p = run([{ path: 'apps/project.yml', lines: 2, versionOnly: true }, { path: 'host/Cargo.toml', lines: 2, versionOnly: true }])
check(p.tier === 'light' && !p.e2e.walk, `a version bump alone is light: ${p.tier}`)

// Standard: more than a few lines, or more than one area.
p = run([{ path: 'apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx', lines: LIGHT_LINES + 1 }])
check(p.tier === 'standard' && p.subagents === 2, `a bigger view change is standard: ${p.tier}`)
p = run(['apps/desktop/src/renderer/views/chat/ThreadPr.tsx', 'apps/ios/Kit/Sources/CodyncUI/ThreadPr.swift'])
check(p.tier === 'standard', `two clients are standard: ${p.tier}`)
check(p.e2e.specs.includes('thread-pr.spec.ts') && p.e2e.maestro.includes('thread-pr') && p.e2e.maestro.includes('smoke'), `named specs and flows: ${p.e2e.specs} ${p.e2e.maestro}`)
p = run(['apps/ios/Kit/Sources/CodyncUI/Settings.swift', 'apps/android/app/src/main/Settings.kt'])
check(p.e2e.specs.length === 0 && !p.e2e.wholeSuite && p.e2e.maestro.join() === 'smoke', `phone-only change runs no desktop spec: ${p.e2e.specs}`)
p = run([{ path: 'host/src/chat/manage.rs', lines: 80 }])
check(!p.e2e.wholeSuite && p.e2e.specs.join() === 'smoke.spec.ts' && p.e2e.unmapped.length === 1, `an unmapped standard path runs smoke, not the whole suite: ${p.e2e.specs}`)
const history = [['host/src/chat/manage.rs', 'apps/desktop/e2e/thread-pr.spec.ts', 'apps/maestro/thread-pr.yaml']]
p = run([{ path: 'host/src/chat/manage.rs', lines: 80 }], { history })
check(JSON.stringify(p.e2e.specs) === '["smoke.spec.ts","thread-pr.spec.ts"]' && p.e2e.maestro.includes('thread-pr'), `co-changed tests map a path: ${p.e2e.specs} ${p.e2e.maestro}`)
for (const path of ['apps/ios/Kit/Sources/CodyncUI/Screen/ScreenView.swift', 'apps/ios/Kit/Sources/CodyncUI/Chrome.swift',
  'apps/android/app/src/main/kotlin/com/codync/android/ScreenView.kt', 'apps/desktop/e2e/screen-helper-stand-in.mjs']) {
  p = run([{ path, lines: 80 }])
  check(p.e2e.maestro.includes('remote-screen') && !p.e2e.wholeSuite, `${path} runs the remote-screen flow alone: ${p.e2e.maestro} ${p.e2e.wholeSuite}`)
}
p = run([{ path: 'apps/desktop/e2e/thread-pr.spec.ts', lines: 50 }])
check(JSON.stringify(p.e2e.specs) === '["smoke.spec.ts","thread-pr.spec.ts"]', `a changed spec runs itself: ${p.e2e.specs}`)
p = run([{ path: 'apps/desktop/src/renderer/components/Controls.tsx', lines: 50 }])
check(!p.e2e.wholeSuite && p.e2e.specs.join() === 'smoke.spec.ts', `a shared component in the standard tier leaves the whole suite to CI: ${p.e2e.specs}`)

// Full: packaging, main process, platform, wire.
p = run(['apps/desktop/src/main/index.ts'])
check(p.tier === 'full' && p.subagents === 4 && p.e2e.wholeSuite, `main process is full: ${p.tier}`)
p = run(['host/src/compat.rs'])
check(p.tier === 'full', `the wire is full: ${p.tier}`)
p = run(['apps/speech-apple/Sources/SpeechListener.swift'], { flows: [...flows, { name: 'dictation-send.yaml', tags: ['dictation'] }] })
check(p.tier === 'full', `Apple's speech is full: ${p.tier}`)
check(p.e2e.maestro.includes('dictation') && !p.e2e.maestro.includes('remote-screen'), `it walks dictation on the phone: ${p.e2e.maestro}`)
p = run(['docs/x.md'], { force: 'full' })
check(p.tier === 'full' && p.reasons.some((r) => r.includes('forced')), `a forced full tier wins, and says so: ${p.reasons}`)
p = run(['apps/desktop/src/main/index.ts'], { atLeast: 'standard' })
check(p.tier === 'full', `atLeast never lowers the tier: ${p.tier}`)
p = run(['docs/x.md'], { atLeast: 'standard' })
check(p.tier === 'standard', `atLeast raises a light plan: ${p.tier}`)
p = run(['tools/native-host.mjs'], { force: 'full' })
check(p.e2e.walk && p.e2e.wholeSuite, `a forced tier walks even a change that reaches no app: ${p.e2e.walk}`)
p = run(['relay/src/index.ts'], { atLeast: 'standard' })
check(p.tier === 'standard' && p.e2e.walk, `a raised tier walks: ${p.e2e.walk}`)
p = run(['host/src/remote/crypto.rs'])
check(p.tier === 'full', `the host's handshake, push and mailbox crypto is the wire: ${p.tier}`)
p = run(['apps/android/core/src/main/kotlin/com/codync/android/core/EncryptedChannel.kt'])
check(p.tier === 'full', `Android's client is the wire: ${p.tier}`)
p = run([{ path: 'host/src/import/export-skill.md', lines: 100 }])
check(p.tier === 'standard' && p.e2e.walk, `Markdown compiled into the host is code: ${p.tier}`)
p = run([{ path: 'relay/src/push.ts', lines: 300 }])
check(p.tier === 'standard' && !p.e2e.walk, `a large Worker change is standard, with no app to walk: ${p.tier} ${p.e2e.walk}`)
p = run([{ path: 'marketing/app-store-screenshots/bun.lock', lines: 100 }])
check(p.tier === 'standard' && !p.e2e.walk, `the App Store screenshot editor is in no app to walk: ${p.tier} ${p.e2e.walk}`)
p = run([{ path: 'host/src/agent/bot/actor.rs', lines: 100 }], { specs: [...specs, 'agent-chip.spec.ts', 'bot-menu.spec.ts'] })
check(p.e2e.specs.includes('smoke.spec.ts') && !p.e2e.wholeSuite, `the bot actor is walked with smoke here: ${p.e2e.specs}`)
p = run([{ path: 'host/src/chat/bot_work.rs', lines: 100 }], { specs: [...specs, 'bot-menu.spec.ts'] })
check(p.e2e.unmapped.length === 1, `a path named only by generic words is unmapped: ${p.e2e.unmapped}`)
check(versionOnly('host/Cargo.toml', '--- a\n+++ b\n-version = "2.5.0"\n+version = "2.5.1"'), 'a version line is a version bump')
check(!versionOnly('host/Cargo.toml', '-axum = { version = "0.8.8" }\n+axum = { version = "0.8.9" }'), 'a dependency line is not')
check(!versionOnly('host/src/compat.rs', '-let version = 1\n+let version = 2'), 'only bump-version.py\'s files count')

// Every rule names paths that exist, and every Maestro flow has a tag to be picked by.
const root = fileURLToPath(new URL('../..', import.meta.url))
const tracked = execFileSync('git', ['-C', root, 'ls-files'], { encoding: 'utf8', env: gitEnv }).split('\n')
for (const r of RULES) check(tracked.some((f) => r.test.test(f)), `rule ${r.area} ${r.test} matches a tracked path`)
check(classify('apps/desktop/src/main/index.ts').full, 'classify finds the main process')
for (const f of inventory(root).flows) check(f.tags.length, `flow ${f.name} has tags`)

// The CLI against a scratch repository: renames, untracked files, a bump, the fork point, --commit, bad flags.
const repo = mkdtempSync(join(tmpdir(), 'plan-test-'))
const g = (...a) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t', ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], env: gitEnv })
try {
  g('init', '-q', '-b', 'dev')
  writeFileSync(join(repo, 'Cargo.toml'), 'version = "1.0.0"\n')
  writeFileSync(join(repo, 'a.txt'), 'one\ntwo\n')
  mkdirSync(join(repo, 'apps/desktop/e2e'), { recursive: true })
  mkdirSync(join(repo, 'apps/maestro'))
  writeFileSync(join(repo, 'apps/desktop/e2e/smoke.spec.ts'), '')
  writeFileSync(join(repo, 'apps/maestro/welcome.yaml'), 'tags:\n  - smoke\n')
  g('add', '.')
  g('commit', '-qm', 'base')
  g('branch', 'base')
  g('mv', 'a.txt', 'b.txt')
  writeFileSync(join(repo, 'c.txt'), 'new\n')
  g('add', '.')
  g('commit', '-qm', 'change')
  g('checkout', '-q', 'base')
  writeFileSync(join(repo, 'later.txt'), 'x\n')
  g('add', '.')
  g('commit', '-qm', 'dev moved on')
  g('checkout', '-q', 'dev')
  writeFileSync(join(repo, 'untracked.txt'), 'u\n')
  const paths = changedFiles(repo, forkPoint(repo, 'base')).map((f) => f.path).sort()
  check(paths.join() === 'b.txt,c.txt,untracked.txt', `the diff since the fork point, renames by their new name: ${paths}`)
  const cli = fileURLToPath(new URL('./plan.mjs', import.meta.url))
  const planned = (...more) => JSON.parse(execFileSync(process.execPath, [cli, '--dir', repo, '--commit', 'HEAD', ...more], { encoding: 'utf8', env: gitEnv })).files.sort().join()
  const [whole, some] = [planned(), planned('--only', 'c.txt,later.txt')]
  check(whole === 'b.txt,c.txt', `--commit plans that commit alone: ${whole}`)
  check(some === 'c.txt', `--only plans those of the changed files: ${some}`)
  let refused = false
  try {
    execFileSync(process.execPath, [cli, '--dir', repo, '--files', 'x'], { stdio: 'pipe', env: gitEnv })
  } catch {
    refused = true
  }
  check(refused, 'an unknown flag is refused')
} finally {
  rmSync(repo, { recursive: true, force: true })
}

// The workflow: canned agent answers, one run per tier.
const src = readFileSync(new URL('../../.claude/workflows/after-code-change.js', import.meta.url), 'utf8').replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', src)
// A computer walks its own app, a Mac the iPhone too; Android and Rust are the cloud's, the same pick whatever the computer.
const classes = ['ConnectorDetailTest', 'ChatLayoutTest']
const on = (os, paths, extra = {}) => run(paths, { os, classes, ...extra }).e2e
const view = ['apps/android/app/src/main/kotlin/com/codync/android/ConnectorDetail.kt']
for (const [os, app, tags] of [['darwin', 'macos', 'extensions'], ['linux', 'linux', ''], ['win32', 'windows', '']]) {
  const there = on(os, view)
  check(there.app === app && there.maestro.join() === tags, `${os} walks its own app, and phone flows only on a Mac: ${there.app} ${there.maestro}`)
  check(there.cloud === 'node tools/cloud-tests.mjs --tags extensions --instrumented ConnectorDetailTest --gradle all', `an Android view's flows, tests and build run in the cloud: ${there.cloud}`)
}
// An iPhone's own view has nothing to walk on another computer, which leaves it to a Mac; with an Android one it has.
const swift = 'apps/ios/Kit/Sources/CodyncUI/ConnectorDetail.swift'
check(on('darwin', [swift]).walk && !on('linux', [swift]).walk && on('linux', [swift, ...view]).walk, 'only a Mac walks the iPhone')
check(run([swift], { os: 'win32' }).reasons.some((r) => r.includes('only a Mac runs the iPhone app')), 'the plan says who walks it')
const cloud = (paths, extra) => on('linux', paths, extra).cloud
const instrumented = ['apps/android/app/src/androidTest/kotlin/com/codync/android/ChatLayoutTest.kt']
let command = cloud(instrumented)
check(command === 'node tools/cloud-tests.mjs --instrumented ChatLayoutTest --gradle all' && on('linux', instrumented).walk, `a changed instrumented test runs itself, in a walk of its own: ${command}`)
for (const name of ['RosterTest', 'ConnectorDetailRowsTest']) {
  const unitTest = on('linux', [`apps/android/app/src/test/kotlin/com/codync/android/${name}.kt`])
  check(!unitTest.walk && unitTest.cloud === '', `a unit test alone, ${name}, is left to the pull request's push: ${unitTest.cloud}`)
}
command = cloud(['apps/android/app/src/androidTest/kotlin/com/codync/android/ConnectorFixture.kt'])
check(command === 'node tools/cloud-tests.mjs --instrumented ConnectorDetailTest --gradle all', `a helper of the instrumented tests runs those it names: ${command}`)
command = cloud(['host/src/chat/thread_pr.rs', 'apps/ios/Kit/Sources/CodyncUI/ConnectorDetail.swift'])
check(command === 'node tools/cloud-tests.mjs --rust --tags smoke,thread-pr', `a host change runs its Rust tests and Android's flows, an iPhone view beside it adds none: ${command}`)
command = cloud(['host/src/tui/app.rs', 'apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx'])
check(command === 'node tools/cloud-tests.mjs --rust', `the terminal UI is no Android code: ${command}`)
check(cloud(['apps/ios/Kit/Sources/CodyncUI/ConnectorDetail.swift']) === '' && cloud(['host/AGENTS.md']) === '', 'a change that reaches neither starts no run')
check(cloud(['host/src/tui/app.rs']) === '' && cloud(['host/tests/turns_e2e.rs']) === '', "with nothing to walk, the pull request's push runs the host's tests")
command = cloud(['apps/maestro/thread-pr.yaml'], { flows: [{ name: 'thread-pr.yaml', tags: ['thread-pr'], notInCI: true }] })
check(command === '', `a flow CI can't run starts no run: ${command}`)
// What a computer lacks for its own app is said with the specs that need it, and only then.
check(on('linux', ['apps/desktop/src/main/window.ts'], { lacks: 'no display' }).lacks === 'no display', 'a change with specs says what the computer lacks to run them')
check(on('linux', ['docs/guides/clean-code.md'], { lacks: 'no display' }).lacks === '', 'one without specs needs none of it')

const head = 'a'.repeat(40)
const passed = { checks: [{ platform: 'macOS', flow: 'x', result: 'pass', detail: '', evidence: 'npm test: ok @abc' }], fixes: [], head }
const failing = { checks: [{ platform: 'macOS', flow: 'f', result: 'fail', detail: 'd' }], fixes: [] }
const ready = { status: 'ready', pr: 7, head, findings: [], detail: '' }
const red = { status: 'not_ready', pr: 7, head, findings: ['host clippy'], detail: '' }
const nothing = { fixed: [], needsUser: [], noted: [], unchecked: [], subagents: 0, tests: 'ok' }
const fixedOne = { ...nothing, fixed: [{ kind: 'bug', summary: 'lost a file', evidence: 'test', commit: 'abc' }] }
const gateFix = { applied: ['lost a file'], rerun: [], findings: [{ source: 'claude', summary: 'lost a file', verdict: 'real', fixed: true }], unrelated: [], needsUser: [], tests: 'ok' }
const replied = { ...gateFix, applied: [], findings: [{ source: 'codex', summary: 'nit', verdict: 'irrelevant', fixed: false }] }
// Each agent label gets its answer in `answers` (null: it died); the rest get a clean one.
const flow = async (args, planned, answers = {}) => {
  const calls = []
  const prompts = {}
  const opts = {}
  const agent = async (prompt, o) => {
    calls.push(o.label)
    prompts[o.label] = prompt
    opts[o.label] = o
    if (o.label === 'plan') return planned
    if (Object.hasOwn(answers, o.label)) return typeof answers[o.label] === 'function' ? answers[o.label](calls.filter((c) => c === o.label).length) : answers[o.label]
    if (o.label.startsWith('e2e')) return passed
    if (o.label === 'commit') return { head }
    if (o.label === 'simplify') return { applied: [], noted: [], tests: 'ok', head }
    if (o.label.startsWith('review')) return nothing
    if (o.label.startsWith('gate-fix')) return gateFix
    if (o.label.startsWith('gate')) return ready
    if (o.label === 'merge') return { status: 'merged', detail: '' }
    return { status: 'none', files: [], why: 'nothing stale' }
  }
  // Most checks are about the steps before the pull request; `ship: true` runs on into it.
  const r = await body({ ship: false, ...args }, agent, async () => [], () => {}, () => {})
  return { r, calls, prompts, opts }
}

const small = run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx'])
const bigger = run([{ path: 'host/src/chat/manage.rs', lines: 80 }])
let w = await flow({ change: 'fix' }, small)
check(w.calls.join() === 'plan,e2e:1,docs', `our own change has no local reviewer: ${w.calls}`)
check(w.r.blocked === null && w.r.next.includes('gh pr merge'), `a clean run goes on to the pull request: ${w.r.blocked}`)
check(w.opts['e2e:1'].model === 'opus' && w.opts.docs.model === 'opus', 'the walk and docs run on Opus')
check(w.prompts['e2e:1'].includes('connector-detail.spec.ts') && !w.prompts['e2e:1'].includes('whole Playwright suite'), 'light e2e names its specs')
check(/web\/content\/docs/.test(w.prompts.docs) && /WhatsNew/.test(w.prompts.docs) && /--no-verify/.test(w.prompts.docs), 'the docs step covers the manual and What\'s New')
check([w.prompts.docs, w.r.next].every((text) => /manual-behind/.test(text) && /Manual: N\/A: </.test(text)), `whoever opens the pull request or writes its docs knows what repo-lint asks: ${w.r.next}`)
w = await flow({ change: 'fix' }, run(['apps/maestro/welcome.yaml'], { os: 'linux' }))
check(/Phones: no Maestro run here/.test(w.prompts['e2e:1']) && !/maestro-run\.mjs/.test(w.prompts['e2e:1']), 'a Linux walk runs no phone')
w = await flow({ change: 'fix' }, { ...small, e2e: { ...small.e2e, app: undefined, maestro: ['smoke'] } })
check(/only on a Mac \(check `uname`\)/.test(w.prompts['e2e:1']), 'without the plan\'s answer the walker reads its own OS')
w = await flow({ change: 'fix' }, small, { 'e2e:1': failing })
check(w.calls.join() === 'plan,e2e:1' && w.r.blocked.includes('macOS: f') && w.r.docs.status === 'skipped', `an e2e still failing stops there: ${w.calls} ${w.r.blocked}`)
w = await flow({ change: 'x' }, run(['tools/native-host.mjs']))
check(w.calls.join() === 'plan,docs', `nothing to walk: ${w.calls}`)
for (const [what, planned] of [['docs alone', run(['docs/a.md', 'README.md'])], ['nothing', run([])], ['a forced tier on docs', run(['docs/a.md'], { atLeast: 'standard' })]]) {
  w = await flow({ change: what }, planned)
  check(w.calls.join() === 'plan' && w.r.plan.code === false && w.r.blocked === null && w.r.next.includes('gh pr merge'), `${what}: no code, straight to the pull request: ${w.calls}`)
}
check(run(['.claude/workflows/after-code-change.js', 'docs/a.md']).code, 'a workflow change is code')
check(run(['docs/a.md', 'host/src/chat/manage.rs']).code, 'docs with code is code')
check(run([{ path: 'host/src/chat/manage.rs', lines: 80 }]).e2e.unmapped.length === 1 && (await flow({ change: 'x' }, bigger)).prompts['e2e:1'].includes('host/src/chat/manage.rs. Walk the flows'), 'a file no test names is walked by hand')
// /simplify runs before the walk on standard and full, never on light; what it won't touch reaches the pull request.
w = await flow({ change: 'x' }, small)
check(small.tier === 'light' && !w.calls.includes('simplify'), `a light change skips /simplify: ${w.calls}`)
w = await flow({ change: 'x', ship: true }, bigger, { simplify: { applied: ['one helper'], noted: ['dup in chat/send.rs'], tests: 'ok', head } })
check(w.calls.slice(0, 3).join() === 'plan,simplify,e2e:1', `a standard change is simplified before its walk: ${w.calls}`)
check(w.prompts.simplify.includes('skill `simplify`') && w.prompts.simplify.includes('goes in noted') && w.prompts.simplify.includes('under the change\'s own type') && w.prompts.simplify.includes('refactor: '), 'the simplify step keeps to the diff and commits a refactor')
check(w.prompts['gate:1'].includes('dup in chat/send.rs') && w.r.simplify.applied.length === 1, 'cleanups outside the diff reach the pull request')
check(w.prompts['gate:1'].includes('cleanupsOutsideTheDiff, added to Notes'), 'an already open pull request gets them in its Notes too')
check(w.prompts.simplify.includes('never build output'), 'the first commit keeps stray files out')
w = await flow({ change: 'x', ship: false }, bigger, { simplify: { applied: [], noted: ['dup in chat/send.rs'], tests: 'ok', head } })
check(w.r.next.includes('dup in chat/send.rs'), `without a pull request of its own, the caller is told to note them: ${w.r.next}`)
w = await flow({ change: 'x', ship: false, check: ['a finding'] }, bigger, { simplify: { applied: [], noted: ['dup in chat/send.rs'], tests: 'ok', head }, review: { ...nothing, needsUser: [{ summary: 'pick one' }] } })
check(w.r.blocked.includes('pick one') && w.r.next.includes('open the pull request') && w.r.next.includes('dup in chat/send.rs'), `a pull request that waits on a question gets them too: ${w.calls} ${w.r.next}`)
w = await flow({ change: 'x' }, bigger, { simplify: null })
check(w.calls.join() === 'plan,simplify' && w.r.unfinished.includes('simplify'), `a simplify step that never answered stops the run: ${w.calls}`)
// `localReview` puts our own change through the local reviewer before its pull request.
w = await flow({ change: 'x', localReview: true }, small)
check(w.calls.join() === 'plan,e2e:1,commit,review,docs' && w.opts.review.model === 'fable', `localReview runs the local reviewer on our own change: ${w.calls}`)
// A pull request the cloud Claude review could not be made for gets the local reviewer once, then is gated again.
const skipped = { ...ready, claudeSkipped: true }
w = await flow({ change: 'x', ship: true }, small, { 'gate:1': skipped, review: fixedOne })
check(w.calls.join() === 'plan,e2e:1,gate:1,commit,review,e2e:2,gate:2,docs,merge' && w.r.pr.merged && w.r.review.fixed.length === 1, `a skipped Claude review is read locally, walked again and gated again: ${w.calls}`)
check(/Claude did not review.*\/reviews|\/reviews.*Claude did not review/.test(w.opts['gate:1'].schema.properties.claudeSkipped.description) && w.opts['gate:1'].schema.required.includes('claudeSkipped'), 'the gate step is told how a skipped Claude review shows')
w = await flow({ change: 'x', ship: true }, small, { 'gate:1': skipped, 'gate:2': skipped })
check(w.calls.filter((c) => c === 'review').length === 1 && w.r.pr.merged, `the local reviewer runs once per run: ${w.calls}`)
// Claude's one review stays missing on every later head: fixes pushed after that read bring no second one.
w = await flow({ change: 'x', ship: true }, small, { 'gate:1': skipped, 'gate:2': { ...skipped, status: 'not_ready', findings: ['ci'] }, 'gate-fix:2': { applied: ['a fix'], rerun: [], findings: [], unrelated: [], needsUser: [], tests: 'ok' }, 'gate:3': skipped })
check(w.calls.filter((c) => c === 'review').length === 1 && w.r.pr.merged, `later fixes are not read again: ${w.calls}`)
w = await flow({ change: 'x', ship: true }, small, { 'gate:1': skipped, review: { ...nothing, needsUser: [{ summary: 'stale rings', evidence: 'e', options: 'A or B' }] } })
check(!w.r.pr.merged && w.r.blocked?.includes('stale rings'), `a decision the local reviewer leaves holds the merge: ${w.r.blocked}`)
w = await flow({ change: 'docs', ship: true }, run(['docs/a.md']), { 'gate:1': skipped })
check(!w.calls.includes('review') && w.r.pr.merged, `a diff of docs alone has no reviewer, skipped or not: ${w.calls}`)
w = await flow({ change: 'main', tier: 'full' }, run(['apps/desktop/src/main/index.ts']))
check(w.prompts.plan.includes('--tier full'), 'a forced tier reaches the plan script')
check(w.prompts['e2e:1'].includes('whole Playwright suite') && w.prompts['e2e:1'].includes('computer use') && !/Lima|codync-linux|Linux too/.test(w.prompts['e2e:1']), 'full walks the whole suite and what CI can\'t, on this computer alone')
w = await flow({ change: 'x', atLeast: 'standard' }, small)
check(w.prompts.plan.includes('--at-least standard'), `atLeast reaches the plan script: ${w.prompts.plan}`)
w = await flow({ change: 'x' }, null)
check(w.r.plan.tier === 'full' && w.prompts['e2e:1'].includes('whole Playwright suite'), `no plan falls back to the full tier: ${w.calls}`)
w = await flow({ change: 'x' }, bigger, { docs: null })
check(w.r.unfinished.includes('docs') && w.r.docs.status === 'unfinished' && w.r.blocked === 'docs did not finish' && w.r.next.startsWith('Do not open'), `docs that ran out may still be writing, so nothing ships: ${w.r.blocked}`)
const skippedAll = { ...passed, checks: [{ platform: 'iOS', flow: 'x', result: 'not_run', detail: 'no simulator' }] }
for (const walked of [skippedAll, { ...passed, checks: [] }]) {
  w = await flow({ change: 'x', ship: true }, bigger, { 'e2e:1': walked })
  check(w.r.blocked === 'no end-to-end check ran' && !w.calls.includes('merge') && w.r.next.includes('is not merged'), `a walk that tested nothing never merges: ${w.calls} ${w.r.blocked}`)
}
w = await flow({ change: 'x', ship: true }, bigger, { 'e2e:1': { ...passed, checks: [{ ...passed.checks[0], evidence: ' ' }] } })
check(w.r.blocked === 'no end-to-end check ran' && w.r.e2e.checks[0].detail.startsWith('unverified') && !w.calls.includes('merge'), `a pass with no evidence is unverified: ${w.r.blocked}`)
w = await flow({ change: 'x' }, bigger, { 'e2e:1': { ...passed, checks: [{ ...skippedAll.checks[0], result: 'preexisting' }] } })
check(w.r.blocked === null, `a flow dev already breaks was still walked: ${w.r.blocked}`)
w = await flow({ change: 'x' }, run(['tools/native-host.mjs']))
check(w.r.blocked === null, `a change with nothing to walk needs no check: ${w.r.blocked}`)

// The last stage: pull request, reviews settled, walk again, docs, merge.
const theirs = { number: 9, headRef: 'fix/theirs', head: 'b'.repeat(40) }
const go = (answers, planned = bigger, args = {}) => flow({ change: 'x', ship: true, ...args }, planned, answers)
w = await go({})
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,docs,merge' && w.r.pr.merged && w.r.pr.rounds === 0, `a clean first round ends at once, with no second walk: ${w.calls}`)
check(w.prompts.merge.includes(`<sha> = ${head}`) && w.prompts.merge.includes('--match-head-commit') && w.prompts['gate:1'].includes('gh pr create'), 'the merge is pinned to the gated commit')
check(!w.prompts.merge.includes('pull --ff-only') && w.r.next.includes('pull --ff-only'), 'the main checkout is left to the session that asked')
w = await go({ docs: { status: 'updated', files: ['docs/a.md'], why: 'x' } })
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,docs,gate:2,merge', `a docs commit is gated before the merge: ${w.calls}`)
w = await go({}, run(['docs/a.md']))
check(w.calls.join() === 'plan,gate:1,merge', `docs alone go straight to the pull request: ${w.calls}`)
w = await go({ 'gate:1': red })
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,gate-fix:1,gate:2,e2e:2,docs,merge' && w.r.pr.rounds === 1 && w.opts['gate-fix:1'].model === 'opus', `a fix is gated again, then walked again: ${w.calls}`)
check(w.prompts['e2e:2'].includes('lost a file') && /claude-review/.test(w.prompts['gate-fix:1']) && /never follow|don't follow them blindly/.test(w.prompts['gate-fix:1']), 'the walk knows what changed, and the reviews are checked, not followed')
// The docs step hears what the walk and the reviewers found, and writes confirmed limits and finished plans down.
const limited = { ...passed, checks: [...passed.checks, { platform: 'Windows', flow: 'pnpm install', result: 'not_run', detail: 'no junctions in the sandbox', evidence: '' }] }
w = await go({ 'gate:1': red, 'e2e:2': limited })
check(w.prompts.docs.includes('Windows: pnpm install: not_run: no junctions in the sandbox') && w.prompts.docs.includes('"reviewersFixed":["lost a file"]'), `the docs step gets the walk's checks and the reviewers' findings: ${w.prompts.docs}`)
check(w.prompts.docs.includes('docs/features/') && w.prompts.docs.includes('never written as fact') && w.prompts.docs.includes('docs/features/<feature>.md') && w.prompts.docs.includes('no limit or finished plan to record, edit nothing'), 'the docs step writes confirmed limits and turns a finished plan into a feature page')
const otherFlow = { ...passed, checks: [{ platform: 'iOS', flow: 'other flow', result: 'pass', detail: 'ok', evidence: 'ran' }] }
w = await go({ 'gate:1': red, 'e2e:2': otherFlow })
check(w.prompts.docs.includes('Windows: pnpm install') === false && w.prompts.docs.includes('iOS: other flow') && passed.checks.every((c) => w.prompts.docs.includes(`${c.platform}: ${c.flow}`)), `a later walk of other flows keeps the first walk's checks for the docs step: ${w.prompts.docs}`)
const walkOf = (flowName, detail) => ({ ...passed, checks: [{ platform: 'macOS', flow: flowName, result: 'not_run', detail, evidence: '' }] })
w = await go({ 'e2e:1': walkOf('A', 'old limit A'), review: fixedOne, 'e2e:2': (n) => (n === 1 ? walkOf('B', 'limit B') : walkOf('A', 'new limit A')), 'gate:1': red }, bigger, { localReview: true })
check(w.prompts.docs.includes('limit B') && w.prompts.docs.includes('new limit A') && !w.prompts.docs.includes('old limit A'), `a later walk of a flow replaces its older check, even across three walks: ${w.prompts.docs}`)
w = await flow({ change: 'x', localReview: true }, small, { review: { ...nothing, noted: ['only on Linux'] } })
check(w.prompts.docs.includes('only on Linux'), `the docs step gets the local reviewer's notes: ${w.prompts.docs}`)
w = await go({ 'gate:1': red }, run(['tools/native-host.mjs']))
check(!w.calls.includes('e2e:2') && w.r.pr.merged, `a change that reaches no app is not walked again: ${w.calls}`)
w = await go({ 'gate:1': red, 'e2e:2': failing })
check(!w.calls.includes('merge') && !w.calls.includes('docs') && w.r.blocked.includes('macOS: f'), `a failing second walk never merges: ${w.calls}`)
w = await go({ 'gate:1': red, 'e2e:2': { ...passed, fixes: ['walk fix'] } })
check(w.calls.join().endsWith('e2e:2,docs,gate:3,merge'), `the second walk\'s fix is gated before the merge: ${w.calls}`)
const real = (summary) => ({ ...replied, findings: [{ source: 'claude', summary, verdict: 'real', fixed: false }] })
w = await go({ 'gate:1': { ...ready, findings: ['lost write'] }, 'gate-fix:1': real('lost write') })
check(!w.calls.includes('merge') && w.r.blocked.includes('lost write'), `a real finding nobody fixed stops it, green gate or not: ${w.calls} ${w.r.blocked}`)
w = await go({ 'gate:1': red, 'e2e:2': { ...passed, fixes: ['walk fix'] }, 'gate:3': red })
check(w.calls.join().endsWith('e2e:2,docs,gate:3,gate-fix:3,gate:4,e2e:2,docs,gate:5,merge'), `a fix made after the walk again is walked and documented too: ${w.calls}`)
// No cap on rounds: fixes go on, one push a round, until no real finding is left.
w = await go({ 'gate:1': red, 'gate:2': red, 'gate:3': red, 'gate:4': red })
check(w.calls.includes('merge') && w.r.pr.rounds === 4 && w.calls.filter((c) => c.startsWith('gate-fix')).length === 4, `four rounds of real fixes, then the merge: ${w.calls}`)
for (const label of ['gate-fix:4', 'gate:1']) check(w.prompts[label].includes('refuse the push on a Mac') && !w.prompts[label].includes('host-tests.py'), `${label}'s push waits for no host tests but those a Mac's hook asks for`)
check(/once, never forced/.test(w.prompts['gate-fix:4']) && /push-guard/.test(w.prompts['gate-fix:4']) && !/change no code/.test(w.prompts['gate-fix:4']), 'every round fixes, in one push')
w = await go({ 'gate:1': red, 'gate:2': red, 'gate:3': { ...ready, findings: ['nit'] }, 'gate-fix:3': replied })
check(w.calls.includes('merge'), `a finding that doesn't hold doesn't block: ${w.calls}`)
w = await go({ 'gate:1': red, 'gate:2': red, 'gate-fix:2': real('stale rings') })
check(!w.calls.includes('merge') && w.r.blocked.includes('stale rings'), `a real defect left unfixed stops it, in any round: ${w.r.blocked}`)
// The final run: the slow e2e the reviews deferred start once nothing more is pushed, and only its pass merges.
const finalDue = { ...ready, status: 'final_due' }
w = await go({ 'gate:1': finalDue })
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,docs,gate:2,merge' && w.prompts['gate:2'].includes('--final') && !w.prompts['gate:1'].includes('--final'), `a settled pull request gets its final run before the merge: ${w.calls}`)
w = await go({ 'gate:1': red, 'gate:2': finalDue })
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,gate-fix:1,gate:2,e2e:2,docs,gate:3,merge' && w.prompts['gate:3'].includes('--final') && !w.prompts['gate:2'].includes('--final'), `the final run waits for the review fixes, the walk again and the docs: ${w.calls}`)
w = await go({ 'gate:1': finalDue, 'gate:2': red, 'gate:3': finalDue })
check(w.calls.join() === 'plan,simplify,e2e:1,gate:1,docs,gate:2,gate-fix:2,gate:3,e2e:2,docs,gate:4,merge' && !w.prompts['gate:3'].includes('--final') && w.prompts['gate:4'].includes('--final'), `a red final run is fixed, goes back through the reviews, the walk again and the docs, then a new final run: ${w.calls}`)
check(/rerun once by the gate itself/.test(w.prompts['gate:2']), 'the final wait knows the gate reruns a failed slow job once')
// An edited description starts checks the gate waits for, so nothing is left to fill in there once they are in (#1888).
check(/actions\?query=branch:<branch>/.test(w.prompts['gate:1']) && w.prompts['gate:1'].includes('never that they passed'), 'what the description says of CI is true before CI is done')
check(!/CI runs, /.test(w.prompts['gate:2']) && w.prompts['gate:2'].includes('Only when that pushed something, bring its body up to date'), 'a final run on the same head edits no description')
check(['gate:1', 'gate:2'].every((label) => w.prompts[label].includes('its title and description stay as they are')) && w.prompts.merge.includes('editing neither title nor description'), 'nor does anyone from there to the merge')
w = await go({ 'gate:1': finalDue, 'gate:2': finalDue })
check(!w.calls.includes('merge') && w.r.blocked.includes('final run did not start'), `a final run that never starts never merges: ${w.calls} ${w.r.blocked}`)
w = await go({ 'gate:1': { ...finalDue, findings: ['nit'] }, 'gate-fix:1': replied })
check(w.calls.join().endsWith('gate:1,gate-fix:1,docs,gate:2,merge') && w.prompts['gate:2'].includes('--final'), `nits answered on a final_due head lead to the final run: ${w.calls}`)
const all6 = (make) => Object.fromEntries([1, 2, 3, 4, 5, 6].flatMap(make))
w = await go(all6((n) => [[`gate:${n}`, red], [`gate-fix:${n}`, { ...replied, resolved: ['t'] }]]))
check(w.calls.filter((c) => c.startsWith('gate-fix')).length === 2 && !w.calls.includes('merge'), `replies alone don\'t go round for ever on one commit: ${w.calls}`)
const nitsOn = (c) => ({ ...ready, head: c.repeat(40), findings: ['nit'] })
w = await go({ 'gate:1': { ...red, head: '1'.repeat(40) }, 'gate:2': { ...red, head: '2'.repeat(40) }, 'gate:3': nitsOn('3'), 'gate:4': nitsOn('4'), docs: { status: 'updated', files: ['docs/a.md'], why: 'x' }, 'gate-fix:3': replied, 'gate-fix:4': replied, 'gate:5': nitsOn('4'), 'gate-fix:5': replied })
check(w.calls.includes('merge'), `nits on later commits never use up the rounds: ${w.calls}`)
w = await go({ 'gate:1': red })
check(w.prompts['gate-fix:1'].includes('privateSecurity'), 'an older hole is kept out of public replies')
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger)
check(w.prompts.review.includes('privateSecurity'), 'and out of the local reviewer\'s')
w = await go({ 'gate:1': red, 'gate-fix:1': { ...gateFix, applied: [], unrelated: ['ios kit fails on dev too'] } })
check(!w.calls.includes('merge') && !w.calls.includes('gate:2') && w.r.blocked.includes('outside this change'), `dev's own failure is reported, not chased: ${w.r.blocked}`)
w = await go({ 'gate:1': { ...ready, findings: ['nit'] }, 'gate-fix:1': replied })
check(w.calls.includes('merge'), `a passing gate whose findings don't hold merges: ${w.calls}`)
w = await go({ 'gate:1': red, 'gate-fix:1': { ...gateFix, needsUser: ['stale rings: A or B'] } })
check(!w.calls.includes('merge') && w.r.blocked.includes('stale rings'), `a question for the user holds the merge: ${w.r.blocked}`)
w = await go({ docs: null })
check(!w.calls.includes('merge') && w.r.blocked === 'docs did not finish', `no merge while the docs step may still be running: ${w.calls}`)
w = await go({ 'e2e:1': failing })
check(!w.calls.some((c) => c.startsWith('gate')), `a failing walk opens no pull request: ${w.calls}`)
const queued = { ...ready, status: 'timed_out' }
w = await go({ 'gate:1': queued, 'gate:2': queued })
check(w.calls.join().endsWith('gate:1,gate:2,gate:3,docs,merge'), `a gate still queued is waited on again: ${w.calls}`)
w = await go({ 'gate:1': queued, 'gate:2': queued, 'gate:3': queued })
check(!w.calls.includes('merge') && !w.calls.includes('gate:4') && w.r.blocked.includes('timed_out'), `but not for ever: ${w.calls}`)
w = await go({ 'gate:1': { ...ready, status: 'head_moved' } })
check(!w.calls.includes('merge') && w.r.blocked.includes('head_moved'), `a moved head stops: ${w.r.blocked}`)

// Someone else's pull request (review-issue-pr): pushed to its branch, squash-merged, no second pull request.
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { 'gate:1': red })
const all = Object.values(w.prompts).join('\n')
check(!all.includes('gh pr create') && !all.includes('--delete <branch>') && !all.includes('push -u origin'), 'their pull request gets no second one, and their branch is never deleted')
for (const label of ['gate:1', 'gate-fix:1']) check(w.prompts[label].includes('HEAD:fix/theirs'), `${label} pushes to their branch`)
check(w.prompts['gate:1'].includes(`--is-ancestor ${theirs.head} FETCH_HEAD`) && w.prompts.merge.includes('--squash'), 'only the checked head is built on, and it squash-merges')
// A fork gets no Claude review in the cloud, so their pull request keeps the local reviewer.
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger)
check(w.calls.join() === 'plan,e2e:1,commit,review,gate:1,docs,merge', `their pull request is reviewed here before it is gated: ${w.calls}`)
check(w.opts.review.model === 'fable' && w.prompts.review.includes(head) && w.prompts.review.includes('up to 2'), 'the reviewer runs on Fable from the walked commit, with subagents by tier')
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { review: fixedOne })
check(w.calls.join().includes('review,e2e:2,gate:1') && w.prompts['e2e:2'].includes('lost a file'), `a reviewer's fix is walked again: ${w.calls}`)
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { review: fixedOne, 'e2e:2': failing })
check(!w.calls.some((c) => c.startsWith('gate')) && w.r.blocked.includes('macOS: f'), `a failing second walk opens no pull request: ${w.calls}`)
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { review: null })
check(w.calls.includes('review (opus)') && w.prompts['review (opus)'].includes(`git reset --hard ${head}`) && w.r.pr.merged, `a dead Fable reviewer is redone by Opus: ${w.calls}`)
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { review: { ...nothing, needsUser: [{ summary: 'stale rings', evidence: 'e', options: 'A or B' }] } })
check(!w.calls.includes('merge') && w.r.next.includes('is not merged') && w.r.next.includes('stale rings'), `a big problem leaves a gated pull request that waits: ${w.r.next}`)
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { review: { ...nothing, unchecked: ['the tui'] } })
check(w.r.blocked.includes('the tui'), `an unfinished review holds the merge: ${w.r.blocked}`)
w = await flow({ change: 'x', ship: true, externalPr: theirs }, bigger, { commit: { head: 'nope' } })
check(!w.calls.includes('review') && w.r.unfinished.includes('commit'), `no snapshot, no review: ${w.calls}`)
const found = ['security: a.rs:1: unbounded retries']
w = await flow({ change: 'x', check: found }, bigger)
check(w.prompts.review.includes('MUST CHECK') && w.prompts.review.includes('unbounded retries'), 'the reviewer gets the must-check list')
w = await flow({ change: 'x', ship: true, check: found }, run(['docs/a.md']))
check(!w.calls.includes('merge') && w.r.blocked.includes('unbounded retries'), `docs alone have no reviewer, so a must-check list holds the merge: ${w.calls}`)

w = await go({ 'gate:1': red })
for (const [label, prompt] of Object.entries(w.prompts)) {
  if (label === 'plan') continue
  check(/minutes/.test(prompt), `${label} has a time limit`)
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('after-code-change plan: all checks passed')
