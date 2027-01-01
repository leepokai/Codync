// A probe, not for the repository: holds the host the phone is paired with still (`/freeze`) and lets it go on
// (`/thaw`), for `zz-walk-frozen.yaml`.
//   node apps/maestro/zz-walk-frozen-setup.mjs <port> <token> <data folder> &
import { execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { leavingNothing, port } from './setup-host.mjs'

const pid = Number(execFileSync('lsof', ['-nP', '-t', `-iTCP:${port}`, '-sTCP:LISTEN'], { encoding: 'utf8' }).trim().split('\n')[0])
if (!pid) throw new Error(`nothing listens on ${port}`)
const thaw = () => process.kill(pid, 'SIGCONT')
const routes = {
  '/freeze': () => process.kill(pid, 'SIGSTOP'),
  '/thaw': thaw,
}
leavingNothing(async () => thaw())
const server = createServer((req, res) => {
  routes[req.url]?.()
  console.log(`${new Date().toISOString()} ${req.url}`)
  res.writeHead(routes[req.url] ? 200 : 404, { 'content-type': 'application/json' }).end('{}')
})
await new Promise((listening) => server.listen(0, '127.0.0.1', listening))
console.log(`-e GATE=http://127.0.0.1:${server.address().port}`)
