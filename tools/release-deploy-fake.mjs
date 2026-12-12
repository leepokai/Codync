// Fake gh, npm and npx (wrangler) for tools/release-deploy-fixture.mjs, whose wrappers on PATH pass the tool's name
// first. Its state (the PR head, Greptile's score, the live version, the applied migrations, every call) is the JSON
// file $FAKE_STATE.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const file = process.env.FAKE_STATE
const st = JSON.parse(readFileSync(file, 'utf8'))
const tool = process.argv[2]
let a = process.argv.slice(3)
st.calls.push([tool, ...a].join(' '))
const out = (v) => { writeFileSync(file, JSON.stringify(st)); process.stdout.write(typeof v === 'string' ? v : JSON.stringify(v)); process.exit(0) }
const fail = (msg) => { writeFileSync(file, JSON.stringify(st)); process.stderr.write(msg + '\n'); process.exit(1) }

if (tool === 'gh') {
  // A release PR into main, so pr-gate.py also needs the iPhone's macOS checks (RELEASE_CHECKS).
  const passed = (workflowName, name) => ({ __typename: 'CheckRun', workflowName, name, status: 'COMPLETED', conclusion: 'SUCCESS' })
  const rollup = [passed('CI', 'build'), passed('iOS Kit', 'test'), ...[1, 2, 3].map((i) => passed('iOS e2e', `iPhone simulator · ${i} of 3`)),
    passed('iOS e2e', 'iphone-reconnect')]
  if (a[0] === 'pr') out({ headRefOid: st.head, baseRefName: 'main', title: 'release', mergeable: 'MERGEABLE', statusCheckRollup: rollup })
  // pr-gate.py's review threads: st.threads, Greptile's own, each {isResolved, replied?}.
  if (a[1] === 'graphql') {
    const nodes = (st.threads ?? []).map((t, i) => ({ isResolved: t.isResolved, path: 'cloud/src/index.ts', line: i + 1,
      comments: { nodes: [{ author: { login: 'greptile-apps' }, body: 'x', url: 'u' + i }, ...(t.replied ? [{ author: { login: 'leepokai' }, body: 'Fixed in 1a2b3c4: x', url: 'r' + i }] : [])] } }))
    out([{ data: { repository: { pullRequest: { reviewThreads: { pageInfo: { hasNextPage: false, endCursor: null }, nodes } } } } }])
  }
  if (a.includes('--slurp')) out([[{ user: { login: 'greptile-apps[bot]' }, body: '<!-- greptile_confidence_score:' + st.score + ' -->\nLast reviewed commit: [x](https://github.com/leepokai/codync/commit/' + st.head + ')' }, { user: { login: 'chatgpt-codex-connector[bot]' }, body: '<!-- codex-review-state:v1 {"code_review":{"status":"completed"}} -->' }]])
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
  if (cmd === 'd1 execute') out('⛅️ wrangler\n' + JSON.stringify([{ results: st.applied.map((name) => ({ name })) }]))
  if (cmd === 'd1 time-travel') out({ bookmark: 'bm-1' })
  if (cmd === 'd1 migrations') { st.applied = readdirSync(join(process.cwd(), 'migrations')); out('applied') }
  if (a[0] === 'rollback') { if (st.failRollback) fail('rollback failed'); st.live = a[1]; out('rolled back') }
}
fail('fake: unexpected ' + tool + ' ' + a.join(' '))
