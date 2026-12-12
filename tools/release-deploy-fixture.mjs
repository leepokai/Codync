// tools/release-deploy.py for real, as release-pr's prompt tells its agent to run it: from a release worktree whose
// origin is a local bare repository, with gh, npm and npx (wrangler) faked on PATH (tools/release-deploy-fake.mjs)
// and production a local server. Used by tools/release-pr-test.mjs.
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { execFile, execFileSync } from 'node:child_process'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'

const exec = promisify(execFile)
const tools = new URL('.', import.meta.url).pathname
// Run from a git hook, GIT_DIR and friends point at the repository being committed: the fixtures must never see them.
export const ENV = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith('GIT_')))
// cloud/src/index.ts's answer to a path no route matches.
const NO_ROUTE = JSON.stringify({ error: { code: 'notFound', message: 'no such route' } })

export const harness = async () => {
  const scratch = mkdtempSync(join(tmpdir(), 'release-deploy-'))
  const bin = join(scratch, 'bin')
  mkdirSync(bin)
  for (const tool of ['gh', 'npm', 'npx']) {
    writeFileSync(join(bin, tool), `#!/bin/sh\nexec "${process.execPath}" "${join(tools, 'release-deploy-fake.mjs')}" ${tool} "$@"\n`)
    chmodSync(join(bin, tool), 0o755)
  }
  let current = null
  // Production: v-old has no /v1/new-thing, nor has any version when newRoute is 'missing' (newRoute 'handler404': the
  // handler answers 404 itself); a version in broken answers 500 to everything.
  const server = http.createServer((req, res) => {
    const st = JSON.parse(readFileSync(current, 'utf8'))
    const send = (code, body = '', headers = {}) => { res.writeHead(code, headers); res.end(body) }
    if (st.broken.includes(st.live)) return send(500)
    if (req.url === '/v1/health' || req.url === '/health') return send(200, '{"ok":true}')
    if (req.url === '/') return send(302, '', { Location: 'https://discord.com/oauth2/authorize?client_id=1' })
    if (req.url === '/v1/new-thing') {
      if (st.live === 'v-old' || st.newRoute === 'missing') return send(404, NO_ROUTE)
      return st.newRoute === 'handler404' ? send(404, JSON.stringify({ error: { code: 'notFound', message: 'notFound' } })) : send(401)
    }
    send(401)
  })
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
  const origin = `http://127.0.0.1:${server.address().port}`

  let fixtures = 0
  // A release branch adding a route, a migration and a relay/ change. merged: merged into main. mainMoves: main gains
  // a cloud/ commit after the branch was cut. dirty: the worktree has an uncommitted cloud/ edit.
  const fixture = ({ merged = false, mainMoves = false, dirty = false } = {}, state = {}) => {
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
    for (const t of ['release-deploy.py', 'pr-gate.py', 'commit-msg.mjs']) put(join('tools', t), readFileSync(join(tools, t), 'utf8'))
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
    if (mainMoves) {
      g('checkout', '-q', 'main'); put('cloud/hotfix.ts', 'fix\n'); g('add', '-A'); g('commit', '-qm', 'hotfix'); g('push', '-q', 'origin', 'main')
      g('checkout', '-q', 'release/2.52.1')
    }
    if (dirty) put('cloud/src/index.ts', 'edited\n')
    const file = join(dir, 'state.json')
    writeFileSync(file, JSON.stringify({ head, score: 5, live: 'v-old', n: 0, messages: {}, applied: ['0001_init.sql'], calls: [], broken: [], ...state }))
    current = file
    const read = () => JSON.parse(readFileSync(file, 'utf8'))
    const set = (change) => writeFileSync(file, JSON.stringify({ ...read(), ...change }))
    const env = { ...ENV, PATH: `${bin}:${process.env.PATH}`, FAKE_STATE: file }
    // Runs a command line against this fixture's fakes and production: (exit code, stdout, stderr).
    const sh = async (cmd) => {
      const p = await exec('/bin/sh', ['-c', `${cmd} --origin ${origin} --settle 0`], { cwd: w, env }).catch((e) => e)
      return { code: p.code ?? 0, stdout: p.stdout, stderr: p.stderr }
    }
    // The agent's part: run the command the prompt names, report the exit code and the last stdout line.
    const runner = async (prompt) => {
      const p = await sh(prompt.match(/run exactly this once, as it is: `([^`]+)`/)[1])
      return { exit_code: p.code, result: JSON.parse(p.stdout.trim().split('\n').at(-1)), diagnosis: p.code ? p.stderr.slice(-200) : '' }
    }
    return { w, head, merge, read, set, sh, runner }
  }
  const close = () => { server.close(); rmSync(scratch, { recursive: true, force: true }) }
  return { fixture, close }
}
