// Checks the review-issue-pr tier rules with canned GitHub metadata: node tools/review-issue-pr/plan-test.mjs
import { parseItems, planItem } from './plan.mjs'

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }

const head = 'a'.repeat(40)
const file = (path, additions, deletions = 0) => ({ path, additions, deletions })
const pr = (files, extra = {}) => planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, files, ...extra })

// Lite: small, one area, nothing sensitive; a test it brings is how it shows the fix.
let p = pr([file('host/src/chat/work/dispatch.rs', 30, 5), file('host/src/chat/work/dispatch_tests.rs', 60)])
check(p.tier === 'lite' && p.security === 'single' && p.confirm === 'test' && p.afterChangeAtLeast === 'none' && p.head_sha === head, `small host fix with a test is lite: ${JSON.stringify(p)}`)
p = pr([file('apps/desktop/src/renderer/views/chat/WorkMark.tsx', 20)])
check(p.tier === 'lite' && p.confirm === 'auto', `small fix without a test is lite but confirmed the usual way: ${p.confirm}`)
p = pr([file('docs/guides/x.md', 12)])
check(p.tier === 'lite', `a docs fix is lite: ${p.tier}`)

// Standard: more than lite, nothing sensitive.
p = pr([file('host/src/chat/a.rs', 100), file('apps/desktop/src/renderer/views/chat/A.tsx', 20)])
check(p.tier === 'standard' && p.security === 'two' && p.afterChangeAtLeast === 'standard', `two areas are standard: ${p.tier}`)
p = pr([file('host/src/chat/a.rs', 200)])
check(p.tier === 'standard', `200 code lines are standard: ${p.tier}`)
p = pr(Array.from({ length: 7 }, (_, i) => file(`host/src/chat/f${i}.rs`, 2)))
check(p.tier === 'standard', `seven files are standard: ${p.tier}`)
p = pr([file('host/src/chat/a.rs', 10), file('host/src/chat/a_tests.rs', 295)])
check(p.tier === 'standard', `a large test count toward the total: ${p.tier}`)

// Full: sensitive paths whatever their size, or a large change.
for (const path of ['.claude/workflows/x.js', 'CLAUDE.md', '.github/workflows/ci.yml', 'tools/x.py', 'apps/desktop/package.json', 'host/Cargo.lock',
  'host/src/api/devices.rs', 'relay/src/index.ts', 'cloud/src/a.ts', 'host/src/vault/mod.rs', 'host/src/screen/computer.rs', 'host/src/api/mod.rs', 'apps/desktop/src/main/index.ts']) {
  p = pr([file(path, 1)])
  check(p.tier === 'full' && p.security === 'two', `${path} is full: ${p.tier}`)
}
p = pr([file('host/src/chat/a.rs', 401)])
check(p.tier === 'full' && p.reasons[0].includes('large'), `401 code lines are full: ${p.reasons}`)
p = pr([file('host/src/chat/a.rs', 10)], { changedFiles: 150 })
check(p.tier === 'full', `more files than GitHub lists are full: ${p.tier}`)
p = pr([file('host/src/chat/a.rs', 10)], { additions: 900, deletions: 200 })
check(p.tier === 'full', `the PR's own totals count: ${p.tier}`)

// Nothing to review: closed, merged or draft items stop at the plan.
check(pr([], { state: 'MERGED' }).skip === 'pr is merged', 'a merged PR is skipped')
check(pr([file('host/src/a.rs', 1)], { isDraft: true }).skip.includes('draft'), 'a draft PR is skipped')
check(planItem('issue', 2, { state: 'CLOSED' }).skip === 'issue is closed', 'a closed issue is skipped')

// Issues: one lens, the usual confirmation, after-change at its own tier; linked PRs are named for the judge.
p = planItem('issue', 3, { state: 'OPEN', closedByPullRequestsReferences: [{ number: 9, state: 'MERGED' }] })
check(p.tier === 'lite' && p.security === 'single' && p.afterChangeAtLeast === 'none' && p.linked[0] === '#9 (merged)', `issue plan: ${JSON.stringify(p)}`)

const items = parseItems('pr 280, Issue #283,pr#7')
check(items.length === 3 && items[1].kind === 'issue' && items[1].number === 283 && items[2].number === 7, `parse: ${JSON.stringify(items)}`)

if (failures) process.exit(1)
console.log('ok')
