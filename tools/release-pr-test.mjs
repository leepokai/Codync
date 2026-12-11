// Self-check for the release-pr workflow's routing, with canned agent results, and for tools/release-deploy.py run
// through it for real against fake gh, npm and wrangler and a fake production: node tools/release-pr-test.mjs
import { readFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { ENV, harness } from './release-deploy-fixture.mjs'

const src = readFileSync(new URL('../.claude/workflows/release-pr.js', import.meta.url), 'utf8')
  .replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', 'workflow', src)

// A gate fix's after-code-change run that walked and reviewed it: one e2e check, nothing holding it.
const afterCodeChange = { e2e: { checks: [{ result: 'pass' }] }, review: { needsUser: [] }, blocked: null }

// Each agent label gets the answer of the longest key it starts with; an array answers its calls in turn. The
// 'after-code-change' answer is that workflow's report (afterCodeChange when not given). It runs as a merge run unless told otherwise; `null` runs it with no args at all, as a plain "pr to main".
const run = async (answers, extra = {}) => {
  const args = extra === null ? {} : { merge: true, ...extra }
  const calls = []
  const seen = {}
  const agent = async (prompt, opts) => {
    calls.push(opts.label)
    const key = Object.keys(answers).filter((k) => opts.label.startsWith(k)).sort((a, b) => b.length - a.length)[0]
    const a = key ? answers[key] : null
    if (typeof a === 'function') return a(prompt, opts)
    if (!Array.isArray(a)) return a
    seen[key] = (seen[key] ?? 0) + 1
    return a[seen[key] - 1] ?? null
  }
  const workflow = async (name, a) => {
    // The plan script picks a release's gate-fix tier from its diff: nothing forces or raises it.
    if (a.tier || a.atLeast || a.e2e) calls.push('after-code-change:tier-forced')
    // The release has its own pull request: after-code-change must not open one.
    if (a.ship !== false) calls.push('after-code-change:ships')
    return Object.hasOwn(answers, 'after-code-change') ? answers['after-code-change'] : afterCodeChange
  }
  const r = await body(args, agent, async () => [], () => {}, () => {}, workflow)
  return { r, calls }
}

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }
const gates = (calls) => calls.filter((c) => c.startsWith('gate:')).length

const facts = { version: '2.52.1', latest_tag: 'v2.52.0', needs_bump: false, ships_code: true, nothing_to_release: false, min_app_raised: false, min_app: '2.51.0', cloud_changed: false, crates_to_bump: [], notes_missing: [], open_prs: [] }
const prepared = { status: 'ready', version: '2.52.1', branch: 'release/2.52.1', worktree: '/w', pr: 600, detail: '' }
const sha = (c) => c.repeat(40)
const ready = { status: 'ready', head: sha('a'), findings: [], detail: '' }
const notReady = { status: 'not_ready', head: sha('b'), findings: ['ci: host clippy'], detail: '' }
const fixed = { applied: ['fixed clippy'], rerun: [], refuted: [], needs_maintainer: [], tests: 'ok' }
const merged = { status: 'merged', merge_commit: sha('m'), detail: '' }
const followed = { status: 'done', detail: '' }
// What the agent running tools/release-deploy.py reports: its exit code and its JSON result line.
const script = (status, exit, extra = {}) => ({ exit_code: exit, result: { status, sha: sha('a'), detail: status, production: 'prod:' + status, ...extra }, diagnosis: exit ? 'read the log' : '' })
const base = { inspect: facts, prepare: prepared, merge: merged, 'follow-up': followed, 'deploy:relay': script('deployed', 0), 'deploy:discord': script('not_changed', 0) }
const deployedCloud = script('deployed', 0, { version: 'v-new', previous_version: 'v-old', migrations_applied: ['0002_x.sql'], check: 'new GET /v1/x 404->401' })
const cloudReady = { status: 'ready', main_needs: [], detail: '' }
const capture = (answer) => { const f = (p) => { f.prompt = p; return answer }; return f }

{
  const { r, calls } = await run({ ...base, 'gate:': [ready] })
  check(r.outcome === 'released' && !calls.some((c) => c.startsWith('fix:')), 'a clean gate merges without a fix round')
}
{
  const merge = capture(merged)
  const { r, calls } = await run({ ...base, merge, 'gate:': [notReady, { ...ready, head: sha('c') }], 'fix:': [fixed] })
  check(r.outcome === 'released' && calls.join() === 'inspect,prepare,gate:1,fix:1,gate:2,merge,deploy:relay,deploy:discord,follow-up', 'a fixed failure merges after the next round, with the tier left to the plan: ' + calls)
  check(/gh pr merge 600 /.test(merge.prompt) && merge.prompt.includes('--match-head-commit ' + sha('c')), 'the merge pins the PR and the head the last gate passed')
}
{
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [{ ...fixed, applied: [], rerun: ['run 1'] }] })
  check(r.outcome === 'released' && gates(calls) === 2, 'a rerun alone takes another round')
}
for (const [report, why] of [[null, 'did not finish'], [{ ...afterCodeChange, blocked: 'review did not finish' }, 'is blocked: review did not finish'], [{ ...afterCodeChange, e2e: { checks: [] } }, 'ran no e2e check']]) {
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [fixed], 'after-code-change': report })
  check(r.outcome === 'stopped' && r.why.endsWith(why) && gates(calls) === 1 && !calls.includes('merge'), 'gate fixes whose after-code-change ' + why + ' stop before the next round')
}
{
  const asking = { ...afterCodeChange, review: { needsUser: [{ summary: 's' }] }, blocked: 'needs a decision: s' }
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [fixed], 'after-code-change': asking })
  check(r.outcome === 'ask' && !calls.includes('merge'), `gate fixes with a problem left for the maintainer ask: ${r.outcome}`)
}
{
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [{ ...fixed, applied: [], refuted: [{ item: 'clippy', why: 'no' }] }] })
  check(r.outcome === 'stopped' && gates(calls) === 1 && !calls.includes('merge'), 'a failing gate with nothing fixed or rerun stops at once')
}
{
  // A thread only refuted is replied to and resolved with nothing to push: the gate is read again, not given up.
  const held = { ...notReady, findings: ['unhandled Greptile thread u0: unresolved'] }
  const answered = { ...fixed, applied: [], refuted: [{ item: 'u0', why: 'not a defect' }], resolved: ['u0'] }
  const { r, calls } = await run({ ...base, 'gate:': [held, ready], 'fix:': [answered] })
  check(r.outcome === 'released' && gates(calls) === 2, 'a thread answered and resolved lets the gate pass on its next read: ' + calls)
}
{
  const { r, calls } = await run({ ...base, 'gate:': [notReady, notReady, notReady, notReady, ready], 'fix:': [fixed, fixed, fixed, fixed] })
  check(r.outcome === 'stopped' && !calls.includes('merge') && gates(calls) === 4, 'stops after 4 rounds without merging')
}
for (const status of ['timed_out', 'failed']) {
  const { r, calls } = await run({ ...base, 'gate:': [{ ...ready, status }] })
  check(r.outcome === 'stopped' && !calls.includes('merge'), `a gate that ${status} stops`)
}
{
  const { r, calls } = await run({ ...base, inspect: { ...facts, min_app_raised: true, min_app: '2.51.0 -> 2.52.0' } })
  check(r.outcome === 'ask' && calls.join() === 'inspect', 'a MIN_APP raise asks before anything')
  const again = await run({ ...base, inspect: { ...facts, min_app_raised: true }, 'gate:': [ready] }, { allowMinAppRaise: true })
  check(again.r.outcome === 'released', 'allowMinAppRaise releases it')
}
{
  const { r, calls } = await run({ ...base, prepare: { status: 'real_agents_failed', detail: 'codex failed' } })
  check(r.outcome === 'stopped' && !calls.some((c) => c.startsWith('gate:')), 'a failed real-agent check stops before the PR gate')
}
{
  const withFinding = { ...ready, findings: ['greptile: P2 naming'] }
  const refuted = { ...fixed, applied: [], refuted: [{ item: 'P2 naming', why: 'not a defect' }] }
  const { r, calls } = await run({ ...base, 'gate:': [withFinding], 'fix:': [refuted] })
  check(r.outcome === 'released' && gates(calls) === 1, 'a ready head whose findings are all refuted merges as it is')
  const gate = capture(withFinding)
  const fix = capture(refuted)
  await run({ ...base, 'gate:': gate, 'fix:': fix })
  check(/reviewThreads/.test(gate.prompt) && /isResolved/.test(gate.prompt) && /originalLine/.test(gate.prompt) && !/commit_id is/.test(gate.prompt), 'the gate lists every unresolved Greptile thread, whatever its commit')
  check(/resolveReviewThread/.test(fix.prompt) && /needs_maintainer thread stays open/.test(fix.prompt), 'the fix round resolves the threads it settled and leaves decisions open')
  const decide = await run({ ...base, 'gate:': [withFinding], 'fix:': [{ ...refuted, needs_maintainer: ['rename the setting?'] }] })
  check(decide.r.outcome === 'ask' && !decide.calls.includes('merge'), 'a finding that needs a decision asks instead of merging')
}
{
  const { r, calls } = await run({ ...base, 'gate:': [{ status: 'head_moved', head: 'h2', detail: 'pushed by someone' }] })
  check(r.outcome === 'stopped' && !calls.includes('merge'), 'a moved head stops')
}
{
  const { r } = await run({ ...base, inspect: { ...facts, nothing_to_release: true } })
  check(r.outcome === 'nothing', 'nothing on dev: nothing to do')
}
{
  const { r, calls } = await run({ ...base, merge: { status: 'merge_failed', detail: 'conflict' }, 'gate:': [ready] })
  check(r.outcome === 'stopped' && !calls.includes('follow-up'), 'a failed merge stops before the follow-up')
  const unfinished = await run({ ...base, 'follow-up': null, 'gate:': [ready] })
  check(unfinished.r.outcome === 'merged_incomplete' && /git merge --no-edit origin\/release\/2\.52\.1/.test(unfinished.r.next), 'a merged release whose follow-up did not finish says what is left')
}
{
  const prepare = capture(prepared)
  const followUp = capture(followed)
  const { r } = await run({ ...base, prepare, 'follow-up': followUp, inspect: { ...facts, needs_bump: true }, 'gate:': [ready] })
  check(r.outcome === 'released' && /bump-version\.py patch\|minor/.test(prepare.prompt) && /Auto Tag/.test(followUp.prompt), 'shipped code with the version at the tag bumps and watches the tag')
  const docsOnly = await run({ ...base, prepare, 'follow-up': followUp, inspect: { ...facts, needs_bump: true, ships_code: false }, 'gate:': [ready] })
  check(docsOnly.r.outcome === 'released' && !/bump-version/.test(prepare.prompt) && /no bump/.test(prepare.prompt) && !/cargo build/.test(prepare.prompt) && !/Auto Tag/.test(followUp.prompt), 'no shipped code: no bump, no real agents, no tag to watch')
}
{
  const followUp = capture(followed)
  const cloudDeploy = capture(deployedCloud)
  const prereq = capture({ ...cloudReady, main_needs: ['secret FOO (created)'] })
  const withCloud = { ...base, 'follow-up': followUp, 'prereq:cloud': prereq, 'deploy:cloud': cloudDeploy, inspect: { ...facts, cloud_changed: true }, 'gate:': [ready] }
  const { r, calls } = await run(withCloud)
  check(r.outcome === 'released' && calls.join() === 'inspect,prepare,gate:1,prereq:cloud,deploy:cloud,merge,deploy:relay,deploy:discord,follow-up', 'cloud/ is checked and main\'s cloud deployed before the merge, the Workers after it: ' + calls)
  check(cloudDeploy.prompt.includes('`python3 tools/release-deploy.py cloud --pr 600 --sha ' + sha('a') + ' --dir /w`') && /run exactly this once/.test(cloudDeploy.prompt), 'the deploy runs the script, pinned to the PR and its gated head')
  check(/Never apply migrations or deploy/.test(prereq.prompt) && !/deploy:main/.test(followUp.prompt), 'only the script deploys: the prerequisite check and the follow-up never do')
  check(r.cloud.includes('v-new') && r.cloud.includes('v-old') && r.cloud.includes('0002_x.sql'), 'the released result carries the cloud deploy: ' + r.cloud)
  const cleanupStep = followUp.prompt.slice(followUp.prompt.indexOf('Cleanup:'))
  check(!/pull --rebase --autostash/.test(followUp.prompt) && /pull --ff-only origin dev/.test(cleanupStep), 'cleanup never autostashes the shared checkout')
  const held = await run({ ...withCloud, 'prereq:cloud': { ...cloudReady, status: 'needs_maintainer', detail: 'secret BAR' } })
  check(held.r.outcome === 'ask' && !held.calls.includes('merge') && !held.calls.includes('deploy:cloud'), 'a cloud prerequisite only the maintainer can make asks before deploying or merging')
  for (const [answer, outcome, said] of [
    [script('refused', 1), 'stopped', /Production: prod:refused/],
    [script('failed', 2), 'ask', /Production: prod:failed/],
    [script('rolled_back', 3), 'ask', /Production: prod:rolled_back/],
    [script('rollback_failed', 4), 'ask', /Production: prod:rollback_failed/],
    [script('deployed', 2), 'ask', /unknown/],
    [script('deployed', 0, { sha: sha('e') }), 'ask', /unknown/],
    [null, 'ask', /unknown/],
  ]) {
    const stuck = await run({ ...withCloud, 'deploy:cloud': answer })
    const what = answer ? `${answer.result.status} (exit ${answer.exit_code}, sha ${answer.result.sha.slice(0, 1)})` : 'no report'
    check(stuck.r.outcome === outcome && !stuck.calls.includes('merge') && said.test(stuck.r.next) && /rerun with \{merge: true\}/.test(stuck.r.next), 'a cloud deploy that ends ' + what + ' never merges: ' + stuck.r.next)
  }
  const unmerged = await run({ ...withCloud, merge: { status: 'merge_failed', detail: 'main moved' } })
  check(unmerged.r.outcome === 'stopped' && unmerged.r.cloud.includes('v-old') && /already runs the gated head/.test(unmerged.r.next) && /serves the hosts already out/.test(unmerged.r.next) && !unmerged.calls.includes('deploy:relay'), 'a failed merge after the cloud deploy says main\'s cloud already runs the release and may stay')
}
{
  const contributor = { number: 700, head: 'fix/google-play-links-main', cross_repository: false }
  const fork = { number: 701, head: 'release/9.9.9', cross_repository: true }
  const oldFlow = { number: 566, head: 'dev', cross_repository: false }
  const prepare = capture(prepared)
  const answers = { ...base, prepare, 'gate:': [ready] }
  const { r } = await run({ ...answers, inspect: { ...facts, open_prs: [contributor, fork, oldFlow] } })
  check(r.outcome === 'released' && r.pr === 600 && /git worktree add/.test(prepare.prompt) && !/#70[01]/.test(prepare.prompt), 'other PRs into main are never reused: a new release branch is cut')
  check(/gh pr close <n>/.test(prepare.prompt) && /#566/.test(prepare.prompt) && r.superseded.join() === '566' && r.other_prs.join() === '700,701', 'a release PR straight from dev is closed as superseded, the others reported')
  const early = await run({ ...answers, inspect: { ...facts, nothing_to_release: true, open_prs: [oldFlow] } })
  check(early.r.outcome === 'nothing' && !early.r.superseded.length && early.r.other_prs.join() === '566', 'nothing is reported closed before prepare ran')
  const own = { number: 650, head: 'release/2.52.1', cross_repository: false }
  const reuse = await run({ ...answers, prepare: capture({ ...prepared, pr: 650 }), inspect: { ...facts, nothing_to_release: true, open_prs: [own] } })
  check(reuse.r.outcome === 'released' && reuse.r.pr === 650, 'our own open release PR is reused')
  const bumped = capture({ ...prepared, version: '2.52.2', branch: 'release/2.52.2', pr: 651 })
  const moved = await run({ ...answers, prepare: bumped, inspect: { ...facts, needs_bump: true, open_prs: [own] } })
  check(moved.r.outcome === 'released' && moved.r.pr === 651 && /gh pr create/.test(bumped.prompt) && /close #650/.test(bumped.prompt) && /--delete release\/2\.52\.1/.test(bumped.prompt), 'a reused release PR that needs a bump moves to a new PR and closes the old one')
  const kept = await run({ ...answers, prepare: capture({ ...prepared, version: '2.52.2', branch: 'release/2.52.2', pr: 650 }), inspect: { ...facts, needs_bump: true, open_prs: [own] } })
  check(kept.r.outcome === 'stopped', 'a bumped release still on the old PR stops')
  const other = await run({ ...answers, inspect: { ...facts, open_prs: [own] } })
  check(other.r.outcome === 'stopped' && !other.calls.some((c) => c.startsWith('gate:')), 'a prepare result naming another PR than the open release PR stops')
}
{
  const { r, calls } = await run({ ...base, 'gate:': [{ ...ready, head: 'h1' }] })
  check(r.outcome === 'stopped' && !calls.includes('merge'), 'a gate without a full head sha never merges')
  for (const bad of [{ branch: 'dev' }, { branch: 'release/2.52.2' }]) {
    const none = await run({ ...base, prepare: { ...prepared, ...bad }, 'gate:': [ready] })
    check(none.r.outcome === 'stopped' && !none.calls.some((c) => c.startsWith('gate:')), 'a prepare result whose branch is not release/<its version> stops: ' + bad.branch)
  }
}

{
  const plainCall = await run({ ...base, 'gate:': [ready] }, null)
  check(plainCall.r.outcome === 'ready' && !['cloud', 'merge', 'follow-up'].some((c) => plainCall.calls.includes(c)), 'a plain "pr to main" with no args stops at the green gate: ' + plainCall.calls)
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [fixed] }, { merge: false })
  check(r.outcome === 'ready' && r.pr === 600 && !calls.includes('merge') && !calls.includes('follow-up'), 'without merge: true it stops once the gate passes: ' + calls)
  const plan = capture(script('planned', 0, { migrations_pending: ['0002_x.sql'] }))
  const cloudRun = await run({ ...base, 'plan:cloud': plan, inspect: { ...facts, cloud_changed: true }, 'gate:': [ready] }, { merge: false })
  check(cloudRun.r.outcome === 'ready' && cloudRun.calls.at(-1) === 'plan:cloud' && !cloudRun.calls.some((c) => /^(prereq|deploy):/.test(c)) && plan.prompt.includes(' --dry-run`') && cloudRun.r.cloud_plan.result.migrations_pending.join() === '0002_x.sql', 'without merge: true the cloud deploy is only planned (dry run): ' + cloudRun.calls)
  const blocked = await run({ ...base, 'plan:cloud': script('refused', 1, { detail: 'head moved' }), inspect: { ...facts, cloud_changed: true }, 'gate:': [ready] }, { merge: false })
  check(blocked.r.outcome === 'ready' && /not ready: head moved/.test(blocked.r.next), 'a plan that would refuse is reported with the ready PR')
  const own = { number: 650, head: 'release/2.52.1', cross_repository: false }
  const prepare = capture({ ...prepared, pr: 650 })
  const again = await run({ ...base, prepare, 'gate:': [ready], inspect: { ...facts, open_prs: [own] } })
  check(again.r.outcome === 'released' && /Skip this step when #650/.test(prepare.prompt), 'the merge run reuses the gated PR without rerunning the real agents')
  const plain = capture({ ...prepared, pr: 650 })
  const first = await run({ ...base, prepare: plain, 'gate:': [ready], inspect: { ...facts, open_prs: [own] } }, { merge: false })
  check(first.r.outcome === 'ready' && !/Skip this step/.test(plain.prompt), 'a run without merge on an open release PR still runs the real agents')
  const raised = { ...base, inspect: { ...facts, min_app_raised: true, min_app: '2.51.0 -> 2.52.0' }, 'gate:': [ready] }
  const approved = await run(raised, { merge: false, allowMinAppRaise: true })
  check(approved.r.outcome === 'ready' && /merge: true/.test(approved.r.next) && /allowMinAppRaise: true/.test(approved.r.next), 'a ready MIN_APP release names both args for the merge run: ' + approved.r.next)
  const asked = await run(raised)
  check(asked.r.outcome === 'ask' && /allowMinAppRaise: true/.test(asked.r.next) && /merge: true/.test(asked.r.next), 'a merge run asking about MIN_APP keeps merge in its rerun: ' + asked.r.next)
  const both = await run(raised, { allowMinAppRaise: true })
  check(both.r.outcome === 'released', 'both args release a MIN_APP raise')
  const held = await run({ ...base, 'prereq:cloud': { status: 'needs_maintainer', main_needs: [], detail: 'secret BAR' }, inspect: { ...facts, cloud_changed: true }, 'gate:': [ready] })
  check(/rerun with \{merge: true\}/.test(held.r.next), 'a merge run held at the cloud check reruns as a merge run')
}

{
  const relay = capture(script('deployed', 0))
  const { r, calls } = await run({ ...base, merge: { ...merged, merge_commit: sha('d') }, 'deploy:relay': relay, 'gate:': [ready] })
  check(r.outcome === 'released' && calls.indexOf('deploy:discord') < calls.indexOf('follow-up') && r.deploys.map((d) => d.result).join() === 'deployed,not_changed', 'the Workers deploy, each by the script, before the follow-up merges back into dev')
  check(relay.prompt.includes('`python3 tools/release-deploy.py relay --merge-commit ' + sha('d') + ' --dir /w`'), 'each Worker deploys from the merge commit')
  const noSha = capture(script('deployed', 0))
  await run({ ...base, merge: { ...merged, merge_commit: undefined }, 'deploy:relay': noSha, 'gate:': [ready] })
  check(noSha.prompt.includes('--merge-commit $(gh pr view 600 '), 'a merge without its sha still gets a runnable command')
  for (const [answer, why] of [[null, 'no report'], [script('rolled_back', 3), 'a rolled-back Worker'], [script('failed', 2), 'a failed Worker'], [script('rollback_failed', 4), 'a broken Worker']]) {
    const bad = await run({ ...base, 'deploy:relay': answer, 'gate:': [ready] })
    check(bad.r.outcome === 'merged_incomplete' && !bad.calls.includes('deploy:discord') && !bad.calls.includes('follow-up') && /relay\/ did not deploy/.test(bad.r.next) && /deploy discord\//.test(bad.r.next) && /git merge --no-edit origin\/release\/2\.52\.1/.test(bad.r.next), 'a follow-up after ' + why + ' stops the release there and names what is left')
    check(bad.r.next.includes('Production: ' + (answer?.result.production ?? 'unknown')), 'what production went through is the script\'s word: ' + bad.r.next)
  }
}

// tools/release-deploy.py for real, against fake gh, npm and wrangler and a fake production (tools/release-deploy-fixture.mjs).
const { fixture: makeFixture, close } = await harness()
const fixture = (opts, state) => {
  const f = makeFixture(opts, state)
  f.answers = { ...base, inspect: { ...facts, cloud_changed: true }, prepare: { ...prepared, worktree: f.w }, 'gate:': [{ ...ready, head: f.head }], 'prereq:cloud': cloudReady, 'plan:cloud': f.runner, 'deploy:cloud': f.runner }
  return f
}
const did = (st, what) => st.calls.some((c) => c.includes(what))

{
  const f = fixture()
  const { r, calls } = await run(f.answers)
  const st = f.read()
  const order = ['d1 time-travel', 'd1 migrations apply', 'npm run deploy:main'].map((c) => st.calls.findIndex((x) => x.includes(c)))
  check(r.outcome === 'released' && calls.indexOf('deploy:cloud') < calls.indexOf('merge') && st.live === 'v1' && st.messages.v1 === 'release ' + f.head, 'the script deploys main\'s cloud from the gated head, then the release merges: ' + (r.why ?? r.cloud))
  check(order.every((n, i) => n >= 0 && (i === 0 || n > order[i - 1])) && st.applied.includes('0002_x.sql'), 'restore point, then migrations, then deploy:main: ' + order)
  check(/new POST \/v1\/new-thing 404->401/.test(r.cloud) && /0002_x\.sql/.test(r.cloud) && /previous v-old/.test(r.cloud), 'the new route answered 401 where the old version had 404: ' + r.cloud)
  check(!did(st, 'actions/runs/') || !st.calls.some((c) => c.includes('/approve')), 'the gate recheck approves nothing')
  const again = await run({ ...f.answers }, { merge: false })
  const plan = again.r.cloud_plan?.result
  check(plan?.status === 'planned' && plan.basis === f.head && plan.diff === 'no change' && !plan.migrations_pending.length, 'a deploy names its commit, so the next plan diffs from what is live: ' + JSON.stringify(plan))
}
{
  const f = fixture()
  const { r, calls } = await run(f.answers, { merge: false })
  const plan = r.cloud_plan?.result
  const st = f.read()
  check(r.outcome === 'ready' && plan?.status === 'planned' && r.cloud_plan.exit_code === 0 && !calls.includes('merge'), 'a dry run plans and the PR waits: ' + JSON.stringify(plan))
  check(plan.migrations_pending.join() === '0002_x.sql' && plan.migrations_from === 'production D1' && plan.routes.new.join() === 'POST ^\\/v1\\/new-thing$' && plan.basis === 'origin/main' && /cloud\/src\/index\.ts/.test(plan.diff), 'the plan lists the migrations, the new route and the diff from what is live')
  const branch = execFileSync('git', ['symbolic-ref', '--short', 'HEAD'], { cwd: f.w, env: ENV, encoding: 'utf8' }).trim()
  check(st.live === 'v-old' && branch === 'release/2.52.1' && !['npm run', 'd1 migrations', 'time-travel', 'rollback'].some((c) => did(st, c)), 'a dry run changes nothing: ' + branch + ' ' + st.calls.filter((c) => !c.startsWith('gh')).join(' | '))
  f.set({ signedOut: true })
  const offline = (await run(f.answers, { merge: false })).r.cloud_plan?.result
  check(offline?.status === 'planned' && offline.previous_version === null && offline.migrations_pending.join() === '0002_x.sql' && /^git: /.test(offline.migrations_from), 'without a wrangler login the plan comes from git alone')
  const refused = await run(f.answers)
  check(refused.r.outcome === 'stopped' && refused.r.deployed.exit_code === 1 && !refused.calls.includes('merge') && /signed in\?\): You are not authenticated/.test(refused.r.deployed.result.detail), 'a real run without a wrangler login refuses before anything')
}
for (const [opts, state, exit, status, live, why] of [
  [{}, { failDeploy: true }, 2, 'failed', 'v-old', /unchanged \(v-old\); migrations 0002_x\.sql stay applied .*bm-1/],
  [{}, { broken: ['v1'] }, 3, 'rolled_back', 'v-old', /v-old is live again/],
  [{}, { newRoute: 'missing' }, 3, 'rolled_back', 'v-old', /new-thing: 404: the new route is missing/],
  [{}, { broken: ['v1'], failRollback: true }, 4, 'rollback_failed', 'v1', /URGENT/],
  [{}, { head: 'c'.repeat(40) }, 1, 'refused', 'v-old', /Production: untouched/],
  [{}, { score: 3 }, 1, 'refused', 'v-old', /Production: untouched/],
  [{}, { threads: [{ isResolved: true, resolvedBy: 'greptile-apps[bot]' }, { isResolved: false, replied: true }] }, 1, 'refused', 'v-old', /Production: untouched/],
  [{ mainMoves: true }, {}, 1, 'refused', 'v-old', /changes cloud\/: merge main into the release branch/],
  [{ dirty: true }, {}, 1, 'refused', 'v-old', /cloud\/ has uncommitted changes/],
]) {
  const f = fixture(opts, state)
  const { r, calls } = await run(f.answers)
  const st = f.read()
  const ok = r.deployed?.exit_code === exit && r.deployed.result.status === status && st.live === live
  const what = JSON.stringify({ ...opts, ...state })
  check(ok && !calls.includes('merge') && why.test(r.next), `${what}: the script exits ${exit} (${status}), ${live} is live and nothing merges: ${r.deployed?.exit_code} ${r.deployed?.result.detail} / ${r.next}`)
  if (exit === 1) check(!did(st, 'npm run') && !did(st, 'd1 migrations apply'), what + ': a refused deploy touches nothing')
}
{
  const f = fixture({}, { newRoute: 'handler404' })
  const { r } = await run(f.answers)
  check(r.outcome === 'released' && f.read().live === 'v1', 'a new route whose handler answers 404 itself is there, not missing: ' + (r.why ?? r.cloud))
  for (const args of ['cloud --pr 600', 'cloud --pr 600 --sha abc', 'relay']) {
    const p = await f.sh('python3 tools/release-deploy.py ' + args)
    check(p.code === 64 && !p.stdout, `bad arguments (${args}) exit 64 before anything: ${p.code}`)
  }
}
{
  const f = fixture({ merged: true })
  const answers = { ...f.answers, inspect: facts, merge: { ...merged, merge_commit: f.merge }, 'deploy:relay': f.runner, 'deploy:discord': f.runner }
  const { r } = await run(answers)
  const st = f.read()
  check(r.outcome === 'released' && r.deploys.map((d) => d.target + ':' + d.result).join() === 'relay:deployed,discord:not_changed' && st.calls.filter((c) => c.startsWith('npm run deploy')).length === 1, 'after the merge only the Worker it changed deploys: ' + JSON.stringify(r.deploys ?? r.next))
  f.set({ broken: ['v2'] })
  const bad = await run({ ...answers, 'deploy:relay': async (p) => { f.set({ live: 'v1', n: 1 }); return f.runner(p) } })
  check(bad.r.outcome === 'merged_incomplete' && bad.r.deploys[0].result === 'rolled_back' && f.read().live === 'v1' && /relay\/ did not deploy/.test(bad.r.next), 'a Worker that breaks its check is rolled back and the release stops there')
}
close()

if (failures) process.exit(1)
console.log('release-pr: all checks passed')
