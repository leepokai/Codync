// Self-check for the after-change tier rules and test picking, and for the workflow's routing on each tier:
//   node tools/after-change/plan-test.mjs
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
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

const specs = ['smoke.spec.ts', 'connector-detail.spec.ts', 'connector-sign-in.spec.ts', 'thread-pr.spec.ts', 'find.spec.ts']
const flows = [
  { name: 'welcome.yaml', tags: ['smoke', 'onboarding'] },
  { name: 'connector-detail.yaml', tags: ['extensions'] },
  { name: 'thread-pr.yaml', tags: ['thread-pr'] },
  { name: 'remote-screen.yaml', tags: ['remote-screen'] },
]
const run = (paths, extra = {}) =>
  plan({ files: paths.map((p) => (typeof p === 'string' ? { path: p, lines: 5 } : p)), specs, flows, ...extra })

check(words('apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx').join() === 'marketplace,connector,detail', 'words split a path')

// Light: nothing that runs in an app, or a small change in one area.
let p = run(['docs/guides/clean-code.md', '.github/workflows/ci.yml', 'tools/after-change/plan.mjs'])
check(p.tier === 'light' && !p.e2e.walk && p.review === 'single', `docs/CI/tools are light with nothing to walk: ${p.tier}`)
p = run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx', 'apps/desktop/src/renderer/views/marketplace/connector.test.ts'])
check(p.tier === 'light', `a small view fix with its unit test is light: ${p.tier}`)
check(JSON.stringify(p.e2e.specs) === JSON.stringify(['connector-detail.spec.ts', 'connector-sign-in.spec.ts', 'smoke.spec.ts']), `it runs only the connector specs: ${p.e2e.specs}`)
p = run(['apps/desktop/src/renderer/components/Controls.tsx'])
check(p.tier === 'light' && !p.e2e.wholeSuite && p.e2e.specs.includes('smoke.spec.ts'), `a light change never runs the whole suite: ${p.e2e.specs}`)
p = run([{ path: 'apps/project.yml', lines: 2, versionOnly: true }, { path: 'host/Cargo.toml', lines: 2, versionOnly: true }])
check(p.tier === 'light' && !p.e2e.walk, `a version bump alone is light: ${p.tier}`)

// Standard: more than a few lines, or more than one area.
p = run([{ path: 'apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx', lines: LIGHT_LINES + 1 }])
check(p.tier === 'standard' && p.review === 'panel', `a bigger view change is standard: ${p.tier}`)
p = run(['apps/desktop/src/renderer/views/chat/ThreadPr.tsx', 'apps/ios/Kit/Sources/CodyncUI/ThreadPr.swift'])
check(p.tier === 'standard', `two clients are standard: ${p.tier}`)
check(p.e2e.specs.includes('thread-pr.spec.ts') && p.e2e.maestro.includes('thread-pr') && p.e2e.maestro.includes('smoke'), `named specs and flows: ${p.e2e.specs} ${p.e2e.maestro}`)
p = run(['apps/ios/Kit/Sources/CodyncUI/Settings.swift', 'apps/android/app/src/main/Settings.kt'])
check(p.e2e.specs.length === 0 && !p.e2e.wholeSuite && p.e2e.maestro.join() === 'smoke', `phone-only change runs no desktop spec: ${p.e2e.specs}`)
p = run([{ path: 'host/src/chat/manage.rs', lines: 80 }])
check(p.e2e.wholeSuite && p.e2e.unmapped.length === 1, `an unmapped standard path runs the whole suite: ${p.e2e.specs}`)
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
check(p.e2e.wholeSuite, `a shared component in the standard tier runs the whole suite: ${p.e2e.specs}`)

// Full: packaging, main process, platform, wire. Platforms widen only for the first three.
p = run(['apps/desktop/src/main/index.ts'])
check(p.tier === 'full' && p.e2e.wholeSuite && p.e2e.platforms === 'all', `main process is full on every platform: ${p.tier} ${p.e2e.platforms}`)
p = run(['host/src/compat.rs'])
check(p.tier === 'full' && p.e2e.platforms === 'this', `the wire is full on this platform: ${p.tier} ${p.e2e.platforms}`)
p = run(['docs/x.md'], { force: 'full' })
check(p.tier === 'full' && p.e2e.platforms === 'all' && p.reasons.some((r) => r.includes('forced')), `a forced full tier wins, on every platform, and says so: ${p.reasons}`)
p = run(['apps/desktop/src/main/index.ts'], { atLeast: 'standard' })
check(p.tier === 'full', `atLeast never lowers the tier: ${p.tier}`)
p = run(['docs/x.md'], { atLeast: 'standard' })
check(p.tier === 'standard', `atLeast raises a light plan: ${p.tier}`)
p = run(['tools/native-host.mjs'], { force: 'full' })
check(p.e2e.walk && p.e2e.wholeSuite, `a forced tier walks even a change that reaches no app: ${p.e2e.walk}`)
p = run(['relay/src/index.ts'], { atLeast: 'standard' })
check(p.tier === 'standard' && p.e2e.walk, `a raised tier walks: ${p.e2e.walk}`)
p = run(['host/src/api/events.rs'], { atLeast: 'full' })
check(p.e2e.platforms === 'all', `asking for full gets every platform even when the diff already is full: ${p.e2e.platforms}`)
p = run(['host/src/remote/crypto.rs'])
check(p.tier === 'full', `the host's handshake, push and mailbox crypto is the wire: ${p.tier}`)
p = run(['apps/android/core/src/main/kotlin/com/codync/android/core/EncryptedChannel.kt'])
check(p.tier === 'full', `Android's client is the wire: ${p.tier}`)
p = run([{ path: 'host/src/import/export-skill.md', lines: 100 }])
check(p.tier === 'standard' && p.e2e.walk, `Markdown compiled into the host is code: ${p.tier}`)
p = run([{ path: 'relay/src/push.ts', lines: 300 }])
check(p.tier === 'standard' && !p.e2e.walk, `a large Worker change gets the panel, with no app to walk: ${p.tier} ${p.e2e.walk}`)
p = run([{ path: 'host/src/agent/bot/actor.rs', lines: 100 }], { specs: [...specs, 'agent-chip.spec.ts', 'bot-menu.spec.ts'] })
check(p.e2e.wholeSuite, `the bot actor reaches every chat: ${p.e2e.specs}`)
p = run([{ path: 'host/src/chat/bot_work.rs', lines: 100 }], { specs: [...specs, 'bot-menu.spec.ts'] })
check(p.e2e.wholeSuite, `a path named only by generic words is unmapped: ${p.e2e.specs}`)
check(versionOnly('host/Cargo.toml', '--- a\n+++ b\n-version = "2.5.0"\n+version = "2.5.1"'), 'a version line is a version bump')
check(!versionOnly('host/Cargo.toml', '-axum = { version = "0.8.8" }\n+axum = { version = "0.8.9" }'), 'a dependency line is not')
check(!versionOnly('host/src/compat.rs', '-let version = 1\n+let version = 2'), 'only bump-version.py\'s files count')

// Every rule names paths that exist, and every Maestro flow has a tag to be picked by.
const root = fileURLToPath(new URL('../..', import.meta.url))
// The pre-commit hook runs this in a copy of the staged tree outside any repository: there every file is a tracked one.
const listTracked = () => {
  try {
    return execFileSync('git', ['-C', root, 'ls-files'], { encoding: 'utf8', env: gitEnv, stdio: ['ignore', 'pipe', 'ignore'] }).split('\n')
  } catch {
    return readdirSync(root, { recursive: true, withFileTypes: true })
      .filter((e) => e.isFile())
      .map((e) => join(e.parentPath, e.name).slice(root.length))
  }
}
const tracked = listTracked()
for (const r of RULES) check(tracked.some((f) => r.test.test(f)), `rule ${r.area} ${r.test} matches a tracked path`)
check(classify('apps/desktop/src/main/index.ts').full, 'classify finds the main process')
for (const f of inventory(root).flows) check(f.tags.length, `flow ${f.name} has tags`)

// The CLI against a scratch repository: renames, untracked files, a bump, the fork point, --commit, bad flags.
const repo = mkdtempSync(join(tmpdir(), 'plan-test-'))
const g = (...a) => execFileSync('git', ['-C', repo, ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], env: gitEnv })
try {
  g('init', '-q', '-b', 'dev')
  g('config', 'user.email', 't@t')
  g('config', 'user.name', 't')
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
  const out = JSON.parse(execFileSync(process.execPath, [cli, '--dir', repo, '--commit', 'HEAD'], { encoding: 'utf8', env: gitEnv }))
  check(out.files.sort().join() === 'b.txt,c.txt', `--commit plans that commit alone: ${out.files}`)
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
const src = readFileSync(new URL('../../.claude/workflows/after-change.js', import.meta.url), 'utf8').replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', src)
const flow = async (args, planned, answers = {}) => {
  const calls = []
  const prompts = {}
  const opts = {}
  const agent = async (prompt, o) => {
    calls.push(o.label)
    prompts[o.label] = prompt
    opts[o.label] = o
    if (o.label.startsWith('plan')) return planned
    const key = Object.keys(answers).find((k) => o.label.startsWith(k))
    if (key) return o.label.endsWith('(opus)') && answers[key] === null ? null : answers[key]
    if (o.label.startsWith('review')) return { findings: [] }
    if (o.label.startsWith('e2e')) return { checks: [{ platform: 'macOS', flow: 'x', result: 'pass', detail: '' }] }
    if (o.label === 'docs') return { status: 'none', files: [], why: 'nothing stale' }
    return { applied: [], skipped: [], tests: 'ok' }
  }
  const parallel = (thunks) => Promise.all(thunks.map((t) => t().catch(() => null)))
  const r = await body(args, agent, parallel, () => {}, () => {})
  return { r, calls, prompts, opts }
}

const lightDocs = run(['docs/a.md'])
let w = await flow({ change: 'docs' }, lightDocs)
check(w.calls.join() === 'plan,review:all', `docs: one reviewer, no fix, e2e or docs step: ${w.calls}`)
check(lightDocs.docsOnly && w.r.docs.status === 'skipped', `a docs-only diff skips the docs step: ${JSON.stringify(w.r.docs)}`)
check(/docs made stale/.test(w.prompts['review:all']) && !/Docs step after/.test(w.prompts['review:all']), 'a docs-only diff\'s reviewer checks stale docs itself')
check(!run(['.claude/workflows/after-change.js', 'docs/a.md']).docsOnly, 'a workflow change is not docs only')
w = await flow({ change: 'fix' }, run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx']))
check(w.calls.join() === 'plan,review:all,e2e:1,docs', `light code without findings: one reviewer, its specs, then the docs step: ${w.calls}`)
check(/Docs step after/.test(w.prompts['review:all']), 'a code diff\'s reviewer leaves stale docs to the docs step')
check(w.opts.docs.model === 'sonnet' && /web\/content\/docs/.test(w.prompts.docs) && /WhatsNew/.test(w.prompts.docs) && /--no-verify/.test(w.prompts.docs), `a light change's docs step runs on Sonnet and covers the manual and What's New: ${JSON.stringify(w.opts.docs)}`)
check(w.prompts['e2e:1'].includes('connector-detail.spec.ts') && !w.prompts['e2e:1'].includes('whole Playwright suite'), 'light e2e names its specs')
w = await flow({ change: 'fix' }, run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx']), {
  'review:all': { findings: [{ file: 'a', severity: 'high', summary: 's', failure_scenario: 'f', fix: 'x' }] },
  verify: { confirmed: [], refuted: [{ summary: 's', why: 'w' }] },
})
check(w.calls.includes('verify') && !w.calls.includes('fix'), `a light finding is verified; refuted, nothing to fix: ${w.calls}`)
w = await flow({ change: 'feature' }, run([{ path: 'host/src/chat/manage.rs', lines: 80 }]))
check(['review:correctness', 'review:completeness', 'review:refactor'].every((l) => w.calls.includes(l)), `standard keeps the review panel: ${w.calls}`)
check(w.prompts['e2e:1'].includes('whole Playwright suite'), 'unmapped standard runs the whole suite')
w = await flow({ change: 'main', tier: 'full' }, run(['apps/desktop/src/main/index.ts']))
check(w.prompts.plan.includes('--tier full'), 'a forced tier reaches the plan script')
check(w.prompts['e2e:1'].includes('Linux') && w.prompts['e2e:1'].includes('whole Playwright suite'), 'full walks every platform with the whole suite')
check(w.r.plan.tier === 'full', 'the result carries the plan')
w = await flow({ change: 'x', atLeast: 'standard' }, run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx']))
check(w.prompts.plan.includes('--at-least standard'), `atLeast reaches the plan script: ${w.prompts.plan}`)
w = await flow({ change: 'x' }, null)
check(w.calls.includes('review:correctness') && w.prompts['e2e:1'].includes('whole Playwright suite'), `no plan falls back to the full flow: ${w.calls}`)
w = await flow({ change: 'x' }, run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx']), {
  'e2e:1': { checks: [{ platform: 'macOS', flow: 'f', result: 'fail', detail: 'd' }] },
  'fix:e2e': { applied: ['a'], skipped: [], tests: 'ok' },
})
check(w.calls.includes('e2e:2') && w.prompts['e2e:2'].includes('macOS: f'), `a fixed e2e failure is walked again alone: ${w.calls}`)
w = await flow({ change: 'x' }, run(['apps/desktop/src/renderer/views/marketplace/ConnectorDetail.tsx']), { 'e2e:1': { checks: [{ platform: 'macOS', flow: 'f', result: 'fail', detail: 'd' }] } })
check(!w.calls.includes('docs') && w.r.docs.status === 'skipped', `a failing e2e gets no docs step: ${w.calls}`)
w = await flow({ change: 'feature' }, run([{ path: 'host/src/chat/manage.rs', lines: 80 }]), { docs: { status: 'updated', files: ['docs/a.md'], commit: 'abc', why: 'w' } })
check(w.calls.at(-1) === 'docs' && w.opts.docs.model === undefined && w.r.docs.commit === 'abc', `standard runs the docs step last on the session's model: ${w.calls}`)
w = await flow({ change: 'feature' }, run([{ path: 'host/src/chat/manage.rs', lines: 80 }]), { docs: null })
check(w.r.unfinished.includes('docs') && w.r.docs.status === 'unfinished', `a docs step that answered nothing is unfinished: ${w.r.unfinished}`)
w = await flow({ change: 'x' }, run([{ path: 'host/src/chat/manage.rs', lines: 80 }]), { fix: null })
check(!w.calls.includes('e2e:1') && w.r.unfinished.includes('fix') && /did not finish/.test(w.r.fix.skipped), `a fix pass that didn't finish is reported, with no e2e after it: ${w.calls} ${w.r.unfinished}`)
check(!w.calls.includes('docs') && w.r.docs.status === 'skipped', `a fix pass that didn't finish gets no docs step: ${w.calls}`)
w = await flow({ change: 'x' }, run([{ path: 'host/src/chat/manage.rs', lines: 80 }]), { 'review:correctness': null })
check(w.r.unfinished.includes('review:correctness'), `a reviewer that answered nothing is unfinished: ${w.r.unfinished}`)
for (const [label, prompt] of Object.entries(w.prompts)) {
  if (label === 'plan') continue
  check(/minutes/.test(prompt), `${label} has a time limit`)
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('after-change plan: all checks passed')
