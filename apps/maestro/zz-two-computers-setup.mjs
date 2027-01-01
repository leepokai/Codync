// A probe, not for the repository: the second computer of zz-two-computers.yaml, "Laptop", a host of its own beside the one the phone
// is paired with ("Desk" meanwhile), and a bot on each: Ada on Desk, Bea on Laptop. The flow tells it what happens there: a pairing link
// (`/pair`), yes to the phone that asks (`/approve`), gone (`/quit`) and back (`/restart`).
//   node apps/maestro/zz-two-computers-setup.mjs <port> <token> <data folder> &
import { spawn } from 'node:child_process'
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'
import { binaryOn } from '../desktop/e2e/host-process.ts'
import { api, leavingNothing, port } from './setup-host.mjs'

const root = resolve(import.meta.dirname, '../..')
const binary = binaryOn(port)
const data = mkdtempSync(join(tmpdir(), 'codync-probe-host-'))
const own = Number(port) + 21000 // outside the sandboxes' ports
const refused = join(data, 'refused-real-agents.log')
writeFileSync(refused, '')
const start = () => {
  const log = openSync(join(data, 'host.log'), 'a')
  const child = spawn(binary, ['serve', '--port', String(own)], {
    env: {
      ...process.env, CODYNC_HOME: data, CODYNC_VAULT: 'folder', CODYNC_CLOUD: 'off', CODYNC_PATH_FIRST: join(root, 'host/tests/fixtures/bin'),
      CODYNC_NET_PROBE: `127.0.0.1:${own}`, CODYNC_DEFAULT_LOGIN_USAGE: 'off', CODYNC_REFUSE_REAL_AGENTS: refused,
    },
    stdio: ['ignore', log, log],
  })
  closeSync(log)
  return child
}
let child = start()
const quit = async () => {
  if (child.exitCode !== null || child.signalCode !== null) return
  const gone = new Promise((done) => child.once('exit', done))
  child.kill()
  await gone
}
const there = async (method, body = {}) => {
  const res = await fetch(`http://127.0.0.1:${own}/api/${method}`, {
    method: 'POST', headers: { Authorization: `Bearer ${readFileSync(join(data, 'token'), 'utf8').trim()}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body),
  })
  if (!res.ok) throw new Error(`${method}: ${res.status} ${await res.text()}`)
  return res.json()
}
const undo = [async () => { await quit(); rmSync(data, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }) }]
leavingNothing(async () => { for (const step of undo.reverse()) await step().catch((error) => console.error(error)) })
const answers = () => there('hello').then(() => true, () => false)
await until(answers, { timeout: 30_000, what: 'Laptop answering' })

const before = (await api('hello')).name
await api('setComputerName', { name: 'Desk' })
undo.push(() => api('setComputerName', { name: before }))
await there('setComputerName', { name: 'Laptop' })
const run = String(Math.random()).slice(2, 5)
const agent = `python3 -X utf8 -u '${join(root, 'host/tests/fixtures/work_agent.py')}'`
const make = async (call, name) => (await call('createBot', { name: `${name}${run}`, backend: 'claude', command: agent, connectors: [], skills: [], notify: false })).bot
const ada = await make(api, 'Ada')
undo.push(() => api('deleteBot', { botId: ada.id }))
const bea = await make(there, 'Bea')
const ready = (hello) => hello.backends.filter((b) => b.available).map((b) => b.id)
console.log(`agents ready: Desk ${ready(await api('hello')).slice(0, 4)}, Laptop ${ready(await there('hello')).slice(0, 4)}`)

const routes = {
  '/pair': async () => ({ pairingUrl: (await there('pairing')).pairingUrl }),
  '/approve': async () => {
    const [request] = (await there('pairingRequests')).requests
    if (request) await there('decidePairing', { requestId: request.requestId, approve: true, join: false })
    return { approved: Boolean(request) }
  },
  '/quit': async () => quit().then(() => ({})),
  '/restart': async () => {
    child = start()
    await until(answers, { timeout: 30_000, what: 'Laptop answering again' })
    return {}
  },
}
const server = createServer(async (req, res) => {
  const answer = (status, body) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
  try {
    answer(routes[req.url] ? 200 : 404, routes[req.url] ? await routes[req.url]() : {})
  } catch (error) {
    answer(500, { error: error.message })
  }
})
await new Promise((listening) => server.listen(0, '127.0.0.1', listening))
console.log(`-e LAPTOP=http://127.0.0.1:${server.address().port} -e ADA=${ada.name} -e BEA=${bea.name}`)
