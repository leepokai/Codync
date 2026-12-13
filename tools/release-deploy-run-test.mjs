// tools/release-deploy.py for real, against fake npm and wrangler and a fake production (tools/release-deploy-fixture.mjs):
// node tools/release-deploy-run-test.mjs
import { execFileSync } from 'node:child_process'
import { ENV, harness } from './release-deploy-fixture.mjs'

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }
const did = (st, what) => st.calls.some((c) => c.includes(what))
const { fixture, close } = await harness()
// Runs the script as the workflow does and returns its exit code and its JSON result line.
const deploy = async (f, args = 'cloud') => {
  const p = await f.sh('python3 tools/release-deploy.py ' + args)
  return { code: p.code, out: p.stdout ? JSON.parse(p.stdout.trim().split('\n').at(-1)) : null, stderr: p.stderr }
}

{
  const f = fixture()
  const { code, out } = await deploy(f)
  const st = f.read()
  const order = ['d1 time-travel', 'd1 migrations apply', 'npm run deploy:main'].map((c) => st.calls.findIndex((x) => x.includes(c)))
  const head = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: f.w, env: ENV, encoding: 'utf8' }).trim()
  check(code === 0 && out.status === 'deployed' && st.live === 'v1' && st.messages.v1 === 'release ' + head, 'the script deploys HEAD and names the commit: ' + JSON.stringify(out))
  check(order.every((n, i) => n >= 0 && (i === 0 || n > order[i - 1])) && st.applied.includes('0002_x.sql'), 'restore point, then migrations, then deploy:main: ' + order)
  check(/new POST \/v1\/new-thing 404->401/.test(out.check) && /0002_x\.sql/.test(out.production), 'the new route answered 401 where the old version had 404: ' + out.check)
  const again = await deploy(f)
  check(again.code === 0 && again.out.status === 'not_changed' && f.read().live === 'v1', 'the same commit again changes nothing: ' + JSON.stringify(again.out))
  // A later commit that leaves cloud/ alone is not a deploy either; one that changes it is.
  f.commit('docs.md', 'x\n')
  check((await deploy(f)).out.status === 'not_changed', 'a commit outside cloud/ is not a deploy')
  const older = head
  f.commit('cloud/src/more.ts', 'x\n')
  const next = await deploy(f)
  check(next.out.status === 'deployed' && f.read().live === 'v2' && !next.out.migrations_pending.length, 'a commit in cloud/ deploys: ' + JSON.stringify(next.out))
  const back = await deploy(f, 'cloud --sha ' + older)
  check(back.out.status === 'not_changed' && f.read().live === 'v2' && /newer/.test(back.out.detail), 'rerunning an older commit never puts older code over a newer deploy: ' + JSON.stringify(back.out))
}
{
  // A deploy that failed is retried by the next run even when that run changed nothing in cloud/ (the live Worker is older).
  const f = fixture({}, { failDeploy: true })
  const failed = await deploy(f)
  check(failed.code === 2 && failed.out.status === 'failed' && f.read().live === 'v-old', 'a failed deploy leaves the live Worker as it was')
  f.set({ failDeploy: false })
  f.commit('docs.md', 'x\n')
  const retried = await deploy(f)
  check(retried.out.status === 'deployed' && f.read().live === 'v1', 'the next run deploys what the live Worker lacks, though it changed nothing in cloud/: ' + JSON.stringify(retried.out))
}
{
  const f = fixture()
  const { code, out } = await deploy(f, 'cloud --dry-run')
  const st = f.read()
  check(code === 0 && out.status === 'planned' && out.migrations_pending.join() === '0002_x.sql' && out.migrations_from === 'production D1' && out.routes.new.join() === 'POST ^\\/v1\\/new-thing$', 'a dry run plans the migrations and the new route: ' + JSON.stringify(out))
  check(st.live === 'v-old' && !['npm run', 'd1 migrations', 'time-travel', 'rollback'].some((c) => did(st, c)), 'a dry run changes nothing')
  f.set({ signedOut: true })
  const offline = (await deploy(f, 'cloud --dry-run')).out
  check(offline.status === 'planned' && offline.previous_version === null && /^git: /.test(offline.migrations_from), 'without a wrangler login the plan comes from git alone')
  const refused = await deploy(f)
  check(refused.code === 1 && /signed in\?\): You are not authenticated/.test(refused.out.detail), 'a real run without a wrangler login refuses before anything')
}
for (const [opts, state, exit, status, live, why] of [
  [{}, { failDeploy: true }, 2, 'failed', 'v-old', /unchanged \(v-old\); migrations 0002_x\.sql stay applied .*bm-1/],
  [{}, { broken: ['v1'] }, 3, 'rolled_back', 'v-old', /v-old is live again/],
  [{}, { newRoute: 'missing' }, 3, 'rolled_back', 'v-old', /new-thing: 404: the new route is missing/],
  [{}, { broken: ['v1'], failRollback: true }, 4, 'rollback_failed', 'v1', /URGENT/],
  [{ dirty: true }, {}, 1, 'refused', 'v-old', /untouched/],
]) {
  const f = fixture(opts, state)
  const { code, out } = await deploy(f)
  const st = f.read()
  const what = JSON.stringify({ ...opts, ...state })
  check(code === exit && out.status === status && st.live === live && why.test(out.production + ' ' + out.detail), `${what}: exit ${exit} (${status}), ${live} live: ${code} ${out?.status} ${out?.production}`)
  if (exit === 4) {
    f.commit('docs.md', 'x\n')
    const after = await deploy(f, 'cloud --settle 0')
    check(after.code === 4 && /live Worker fails its checks/.test(after.out.detail), 'a later push never turns green over the broken Worker: ' + JSON.stringify(after.out))
  }
  if (exit === 1) check(!did(st, 'npm run') && !did(st, 'd1 migrations apply'), what + ': a refused deploy touches nothing')
}
{
  // --no-install: the packages are there already (the build job), so no npm ci; missing, it refuses.
  const f = fixture({ modules: true })
  const ok = await deploy(f, 'cloud --no-install')
  check(ok.out.status === 'deployed' && !did(f.read(), 'npm ci'), 'with --no-install and node_modules there, npm ci never runs: ' + JSON.stringify(ok.out))
  const bare = fixture()
  const missing = await deploy(bare, 'cloud --no-install')
  check(missing.code === 1 && /node_modules is missing/.test(missing.out.detail) && !did(bare.read(), 'npm run'), 'with --no-install and no node_modules it refuses')
}
{
  const f = fixture()
  const dev = await deploy(f, 'cloud --env dev')
  const st = f.read()
  check(dev.out.status === 'deployed' && did(st, 'npm run deploy:dev') && did(st, 'time-travel info codync-dev') && did(st, 'd1 migrations apply codync-dev'), 'the dev environment deploys deploy:dev against the dev database: ' + st.calls.join(' | '))
  const wr = (st) => st.calls.filter((c) => c.startsWith('npx'))
  check(wr(st).length > 5 && wr(st).every((c) => c.endsWith(' --env dev')), 'every wrangler call of a dev run names --env dev (else it reads production): ' + wr(st).join(' | '))
  const prod = fixture()
  await deploy(prod)
  check(wr(prod.read()).length > 5 && wr(prod.read()).every((c) => !c.includes('--env')), 'a main run passes no --env')
  for (const args of ['cloud --sha abc', 'relay --env dev', 'cloud --env prod']) {
    const p = await deploy(f, args)
    check(p.code === 64 && !p.out, `bad arguments (${args}) exit 64 before anything: ${p.code}`)
  }
  const relay = fixture()
  check((await deploy(relay, 'relay')).out.status === 'deployed' && did(relay.read(), 'npm run deploy'), 'relay deploys from its folder')
}
close()

if (failures) process.exit(1)
console.log('release-deploy run: all checks passed')
