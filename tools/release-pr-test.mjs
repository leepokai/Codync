// Self-check for the release-pr workflow's routing, with canned agent results, and for tools/release-deploy.py run
// for real against fake gh, npm and wrangler and a fake production: node tools/release-pr-test.mjs
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { execFile, execFileSync } from 'node:child_process'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'

const src = readFileSync(new URL('../.claude/workflows/release-pr.js', import.meta.url), 'utf8')
  .replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', 'workflow', src)

// A gate fix's after-change run that reviewed and walked it: one e2e check, nothing failed.
const afterChange = { e2e: { checks: [{ result: 'pass' }] }, review: { confirmed: [] }, fix: {} }

// Each agent label gets the answer of the longest key it starts with; an array answers its calls in turn. The
// 'after-change' answer is that workflow's report (afterChange when not given). It runs as a merge run unless told otherwise; `null` runs it with no args at all, as a plain "pr to main".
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
  const workflow = async () => (Object.hasOwn(answers, 'after-change') ? answers['after-change'] : afterChange)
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
const script = (status, exit, extra = {}) => ({ exit_code: exit, result: { status, sha: sha('a'), detail: status, ...extra }, diagnosis: exit ? 'read the log' : '' })
const base = { inspect: facts, prepare: prepared, merge: merged, 'follow-up': followed, 'deploy:relay': script('deployed', 0), 'deploy:discord': script('not_changed', 0) }
const deployedCloud = script('deployed', 0, { version: 'v-new', previous_version: 'v-old', migrations: '0002_x.sql', check: 'new GET /v1/x 404->401' })
const cloudReady = { status: 'ready', main_needs: [], detail: '' }
const capture = (answer) => { const f = (p) => { f.prompt = p; return answer }; return f }

{
  const { r, calls } = await run({ ...base, 'gate:': [ready] })
  check(r.outcome === 'released' && !calls.some((c) => c.startsWith('fix:')), 'a clean gate merges without a fix round')
}
{
  const merge = capture(merged)
  const { r, calls } = await run({ ...base, merge, 'gate:': [notReady, { ...ready, head: sha('c') }], 'fix:': [fixed] })
  check(r.outcome === 'released' && calls.join() === 'inspect,prepare,gate:1,fix:1,gate:2,merge,deploy:relay,deploy:discord,follow-up', 'a fixed failure merges after the next round: ' + calls)
  check(/gh pr merge 600 /.test(merge.prompt) && merge.prompt.includes('--match-head-commit ' + sha('c')), 'the merge pins the PR and the head the last gate passed')
}
{
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [{ ...fixed, applied: [], rerun: ['run 1'] }] })
  check(r.outcome === 'released' && gates(calls) === 2, 'a rerun alone takes another round')
}
for (const [report, why] of [[null, 'did not finish'], [{ e2e: { checks: [] } }, 'ran no e2e check'], [{ e2e: { checks: [{ result: 'fail' }] } }, 'failed an e2e check']]) {
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [fixed], 'after-change': report })
  check(r.outcome === 'stopped' && r.why.endsWith(why) && gates(calls) === 1 && !calls.includes('merge'), 'gate fixes whose after-change ' + why + ' stop before the next round')
}
{
  const { r, calls } = await run({ ...base, 'gate:': [notReady, ready], 'fix:': [{ ...fixed, applied: [], refuted: [{ item: 'clippy', why: 'no' }] }] })
  check(r.outcome === 'stopped' && gates(calls) === 1 && !calls.includes('merge'), 'a failing gate with nothing fixed or rerun stops at once')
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
    [script('refused', 1), 'stopped', /not touched/],
    [script('failed', 2, { migrations: '0002_x.sql', restore_point: 'bm-1' }), 'ask', /unchanged; the migrations it applied stay .*bm-1/],
    [script('rolled_back', 3, { previous_version: 'v-old' }), 'ask', /rolled back: v-old is live again/],
    [script('rollback_failed', 4), 'ask', /URGENT/],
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
  const plan = capture(script('planned', 0, { migrations: '0002_x.sql' }))
  const cloudRun = await run({ ...base, 'plan:cloud': plan, inspect: { ...facts, cloud_changed: true }, 'gate:': [ready] }, { merge: false })
  check(cloudRun.r.outcome === 'ready' && cloudRun.calls.at(-1) === 'plan:cloud' && !cloudRun.calls.some((c) => /^(prereq|deploy):/.test(c)) && plan.prompt.includes(' --dry-run`') && cloudRun.r.cloud_plan.result.migrations === '0002_x.sql', 'without merge: true the cloud deploy is only planned (dry run): ' + cloudRun.calls)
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
    check(answer?.exit_code !== 4 || /URGENT/.test(bad.r.next), 'a broken Worker is urgent')
  }
}

// tools/release-deploy.py for real, as the workflow's prompt tells its agent to run it, from a release worktree whose
// origin is a local bare repository, with gh, npm and npx (wrangler) faked on PATH and production a local server.
const FAKE = `#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
const file = process.env.FAKE_STATE
const st = JSON.parse(readFileSync(file, 'utf8'))
const tool = basename(process.argv[1])
let a = process.argv.slice(2)
st.calls.push([tool, ...a].join(' '))
const out = (v) => { writeFileSync(file, JSON.stringify(st)); process.stdout.write(typeof v === 'string' ? v : JSON.stringify(v)); process.exit(0) }
const fail = (msg) => { writeFileSync(file, JSON.stringify(st)); process.stderr.write(msg + '\\n'); process.exit(1) }
if (tool === 'gh') {
  if (a[0] === 'pr') out({ headRefOid: st.head, mergeable: 'MERGEABLE', statusCheckRollup: [{ __typename: 'CheckRun', name: 'build', status: 'COMPLETED', conclusion: 'SUCCESS' }] })
  if (a.includes('--slurp')) out([[{ user: { login: 'greptile-apps[bot]' }, body: '<!-- greptile_confidence_score:' + st.score + ' -->\\nLast reviewed commit: [x](https://github.com/leepokai/codync/commit/' + st.head + ')' }]])
  out('[]')
}
if (tool === 'npm' && a[0] === 'ci') out('')
if (tool === 'npm' && a[0] === 'run') {
  if (st.failDeploy) fail('deploy failed: 10021')
  const id = 'v' + ++st.n
  st.live = id
  st.messages[id] = a[a.indexOf('--message') + 1]
  out('Uploaded ' + id)
}
if (tool === 'npx') {
  a = a.slice(a.indexOf('wrangler') + 1)
  if (st.signedOut) fail('You are not authenticated')
  const cmd = a.slice(0, 2).join(' ')
  if (cmd === 'deployments status') out({ versions: [{ version_id: st.live, percentage: 100 }] })
  if (cmd === 'versions view') out({ annotations: { 'workers/message': st.messages[a[2]] ?? '' } })
  if (cmd === 'd1 execute') out('⛅️ wrangler\\n' + JSON.stringify([{ results: st.applied.map((name) => ({ name })) }]))
  if (cmd === 'd1 time-travel') out({ bookmark: 'bm-1' })
  if (cmd === 'd1 migrations') { st.applied = readdirSync(join(process.cwd(), 'migrations')); out('applied') }
  if (a[0] === 'rollback') { if (st.failRollback) fail('rollback failed'); st.live = a[1]; out('rolled back') }
}
fail('fake: unexpected ' + tool + ' ' + a.join(' '))
`
const exec = promisify(execFile)
// Run from a git hook, GIT_DIR and friends point at the repository being committed: the fixtures must never see them.
const ENV = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith('GIT_')))
const scratch = mkdtempSync(join(tmpdir(), 'release-deploy-'))
const bin = join(scratch, 'bin')
mkdirSync(bin)
writeFileSync(join(bin, 'fake.mjs'), FAKE)
chmodSync(join(bin, 'fake.mjs'), 0o755)
for (const tool of ['gh', 'npm', 'npx']) symlinkSync(join(bin, 'fake.mjs'), join(bin, tool))
let current = null
// Production: v-old has no /v1/new-thing; a version in broken answers 500 to everything.
const server = http.createServer((req, res) => {
  const st = JSON.parse(readFileSync(current, 'utf8'))
  const send = (code, body = '', headers = {}) => { res.writeHead(code, headers); res.end(body) }
  if (st.broken.includes(st.live)) return send(500)
  if (req.url === '/v1/health' || req.url === '/health') return send(200, '{"ok":true}')
  if (req.url === '/') return send(302, '', { Location: 'https://discord.com/oauth2/authorize?client_id=1' })
  if (req.url === '/v1/new-thing') return send(st.live === 'v-old' ? 404 : 401)
  send(401)
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const ORIGIN = `http://127.0.0.1:${server.address().port}`
const tools = new URL('.', import.meta.url).pathname

let fixtures = 0
// A release branch adding a route, a migration and a relay/ change; merged into main when asked.
const fixture = ({ merged = false } = {}, state = {}) => {
  const dir = join(scratch, 'f' + ++fixtures)
  const w = join(dir, 'w')
  const g = (...a) => execFileSync('git', a, { cwd: w, env: ENV, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
  const put = (path, text) => { mkdirSync(join(w, path, '..'), { recursive: true }); writeFileSync(join(w, path), text) }
  mkdirSync(w, { recursive: true })
  execFileSync('git', ['init', '-q', '--bare', '-b', 'main', join(dir, 'origin.git')], { env: ENV })
  g('init', '-q', '-b', 'main')
  g('remote', 'add', 'origin', join(dir, 'origin.git'))
  g('config', 'user.email', 'test@example.com')
  g('config', 'user.name', 'test')
  put('cloud/src/index.ts', 'const routes = [\n  ["GET", /^\\/v1\\/health$/, api.health],\n  ["GET", /^\\/v1\\/me$/, api.me],\n];\n')
  put('cloud/migrations/0001_init.sql', 'create table a (x);\n')
  put('relay/index.ts', 'one\n')
  put('discord/index.ts', 'one\n')
  for (const t of ['release-deploy.py', 'pr-gate.py']) { mkdirSync(join(w, 'tools'), { recursive: true }); copyFileSync(join(tools, t), join(w, 'tools', t)) }
  g('add', '-A'); g('commit', '-qm', 'main'); g('push', '-q', 'origin', 'main')
  g('checkout', '-qb', 'release/2.52.1')
  put('cloud/src/index.ts', 'const routes = [\n  ["GET", /^\\/v1\\/health$/, api.health],\n  ["GET", /^\\/v1\\/me$/, api.me],\n  ["POST", /^\\/v1\\/new-thing$/, api.x],\n];\n')
  put('cloud/migrations/0002_x.sql', 'create table b (y);\n')
  put('relay/index.ts', 'two\n')
  g('add', '-A'); g('commit', '-qm', 'release'); g('push', '-q', 'origin', 'HEAD')
  const head = g('rev-parse', 'HEAD')
  let merge
  if (merged) {
    g('checkout', '-q', 'main'); g('merge', '-q', '--no-ff', '-m', 'Merge release', 'release/2.52.1'); g('push', '-q', 'origin', 'main')
    merge = g('rev-parse', 'HEAD')
  }
  const file = join(dir, 'state.json')
  writeFileSync(file, JSON.stringify({ head, score: 5, live: 'v-old', n: 0, messages: {}, applied: ['0001_init.sql'], calls: [], broken: [], ...state }))
  current = file
  const read = () => JSON.parse(readFileSync(file, 'utf8'))
  const set = (change) => writeFileSync(file, JSON.stringify({ ...read(), ...change }))
  // The agent's part: run the command the prompt names, report the exit code and the last stdout line.
  const runner = async (prompt) => {
    const cmd = prompt.match(/run exactly this once, as it is: `([^`]+)`/)[1]
    const env = { ...ENV, PATH: `${bin}:${process.env.PATH}`, FAKE_STATE: file }
    const p = await exec('/bin/sh', ['-c', `${cmd} --origin ${ORIGIN} --settle 0`], { cwd: w, env }).catch((e) => e)
    const lines = p.stdout.trim().split('\n')
    return { exit_code: p.code ?? 0, result: JSON.parse(lines.at(-1)), diagnosis: p.code ? p.stderr.slice(-200) : '' }
  }
  const answers = { ...base, inspect: { ...facts, cloud_changed: true }, prepare: { ...prepared, worktree: w }, 'gate:': [{ ...ready, head }], 'prereq:cloud': cloudReady, 'plan:cloud': runner, 'deploy:cloud': runner }
  return { w, head, merge, read, set, runner, answers }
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
  check(plan?.status === 'planned' && plan.basis === f.head && plan.diff === 'no change' && plan.migrations === 'none', 'a deploy names its commit, so the next plan diffs from what is live: ' + JSON.stringify(plan))
}
{
  const f = fixture()
  const { r, calls } = await run(f.answers, { merge: false })
  const plan = r.cloud_plan?.result
  const st = f.read()
  check(r.outcome === 'ready' && plan?.status === 'planned' && r.cloud_plan.exit_code === 0 && !calls.includes('merge'), 'a dry run plans and the PR waits: ' + JSON.stringify(plan))
  check(plan.migrations === '0002_x.sql' && plan.migrations_from === 'production D1' && plan.routes.new.join() === 'POST ^\\/v1\\/new-thing$' && plan.basis === 'origin/main' && /cloud\/src\/index\.ts/.test(plan.diff), 'the plan lists the migrations, the new route and the diff from what is live')
  const branch = execFileSync('git', ['symbolic-ref', '--short', 'HEAD'], { cwd: f.w, env: ENV, encoding: 'utf8' }).trim()
  check(st.live === 'v-old' && branch === 'release/2.52.1' && !['npm run', 'd1 migrations', 'time-travel', 'rollback'].some((c) => did(st, c)), 'a dry run changes nothing: ' + branch + ' ' + st.calls.filter((c) => !c.startsWith('gh')).join(' | '))
  f.set({ signedOut: true })
  const offline = (await run(f.answers, { merge: false })).r.cloud_plan?.result
  check(offline?.status === 'planned' && offline.previous_version === null && offline.migrations === '0002_x.sql' && /^git: /.test(offline.migrations_from), 'without a wrangler login the plan comes from git alone')
  const refused = await run(f.answers)
  check(refused.r.outcome === 'stopped' && refused.r.deployed.exit_code === 1 && !refused.calls.includes('merge') && /signed in\?\): You are not authenticated/.test(refused.r.deployed.result.detail), 'a real run without a wrangler login refuses before anything')
}
for (const [state, exit, status, live, why] of [
  [{ failDeploy: true }, 2, 'failed', 'v-old', /unchanged; the migrations it applied stay .*bm-1/],
  [{ broken: ['v1'] }, 3, 'rolled_back', 'v-old', /v-old is live again/],
  [{ broken: ['v1'], failRollback: true }, 4, 'rollback_failed', 'v1', /URGENT/],
  [{ head: 'c'.repeat(40) }, 1, 'refused', 'v-old', /not touched/],
  [{ score: 3 }, 1, 'refused', 'v-old', /not touched/],
]) {
  const f = fixture({}, state)
  const { r, calls } = await run(f.answers)
  const st = f.read()
  const ok = r.deployed?.exit_code === exit && r.deployed.result.status === status && st.live === live
  check(ok && !calls.includes('merge') && why.test(r.next), `${JSON.stringify(state)}: the script exits ${exit} (${status}), ${live} is live and nothing merges: ${r.deployed?.exit_code} ${r.deployed?.result.detail} / ${r.next}`)
  if (exit === 1) check(!did(st, 'npm run') && !did(st, 'd1 migrations apply'), 'a refused deploy touches nothing')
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
server.close()
rmSync(scratch, { recursive: true, force: true })

if (failures) process.exit(1)
console.log('release-pr: all checks passed')
