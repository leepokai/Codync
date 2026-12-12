// tools/release-deploy.py for real, as the Cloudflare deploy workflow runs it: from a worktree whose origin is a local
// bare repository, with npm and npx (wrangler) faked on PATH (tools/release-deploy-fake.mjs) and production a local
// server. Used by tools/release-deploy-run-test.mjs.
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
  for (const tool of ['npm', 'npx']) {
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
  // A worktree on a branch that adds a route, a migration and a relay/ change to main. dirty: an uncommitted cloud/ edit.
  // modules: cloud/node_modules exists (the build job installed it).
  const fixture = ({ dirty = false, modules = false } = {}, state = {}) => {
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
    put('tools/release-deploy.py', readFileSync(join(tools, 'release-deploy.py'), 'utf8'))
    put('.gitignore', 'node_modules/\n')
    g('add', '-A'); g('commit', '-qm', 'main'); g('push', '-q', 'origin', 'main')
    g('checkout', '-qb', 'release/2.52.1')
    put('cloud/src/index.ts', 'const routes = [\n  ["GET", /^\\/v1\\/health$/, api.health],\n  ["GET", /^\\/v1\\/me$/, api.me],\n  ["POST", /^\\/v1\\/new-thing$/, api.x],\n];\n')
    put('cloud/migrations/0002_x.sql', 'create table b (y);\n')
    put('relay/index.ts', 'two\n')
    g('add', '-A'); g('commit', '-qm', 'release'); g('push', '-q', 'origin', 'HEAD')
    const head = g('rev-parse', 'HEAD')
    if (dirty) put('cloud/src/index.ts', 'edited\n')
    if (modules) put('cloud/node_modules/.keep', '')
    // A later commit on the branch, pushed: what a new push to dev or main adds.
    const commit = (path, text) => { g('checkout', '-q', 'release/2.52.1'); put(path, text); g('add', '-A'); g('commit', '-qm', 'next'); g('push', '-q', 'origin', 'release/2.52.1'); return g('rev-parse', 'HEAD') }
    const file = join(dir, 'state.json')
    writeFileSync(file, JSON.stringify({ live: 'v-old', n: 0, messages: {}, applied: ['0001_init.sql'], calls: [], broken: [], ...state }))
    current = file
    const read = () => JSON.parse(readFileSync(file, 'utf8'))
    const set = (change) => writeFileSync(file, JSON.stringify({ ...read(), ...change }))
    const env = { ...ENV, PATH: `${bin}:${process.env.PATH}`, FAKE_STATE: file }
    // Runs a command line against this fixture's fakes and production: (exit code, stdout, stderr).
    const sh = async (cmd) => {
      const p = await exec('/bin/sh', ['-c', `${cmd} --origin ${origin} --settle 0`], { cwd: w, env }).catch((e) => e)
      return { code: p.code ?? 0, stdout: p.stdout, stderr: p.stderr }
    }
    return { w, head, commit, read, set, sh }
  }
  const close = () => { server.close(); rmSync(scratch, { recursive: true, force: true }) }
  return { fixture, close }
}
