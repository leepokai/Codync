// The computer's side of `stop-becomes-call.yaml`: `GET /stop?bot=<id>&after=<ms>` answers at once and ends the bot's
// reply that long after, while the flow's finger is down (a flow does one thing at a time). Ctrl-C stops it.
//   node apps/maestro/stop-becomes-call-server.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)"
import { createServer } from 'node:http'

const [port, token] = process.argv.slice(2)
const server = createServer((req, res) => {
  const asked = new URL(req.url, 'http://127.0.0.1').searchParams
  res.end()
  // sleep-ok: the reply has to end while the finger is down, and nothing tells when Maestro put it there.
  setTimeout(async () => {
    const stopped = await fetch(`http://127.0.0.1:${port}/api/stop`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ botId: asked.get('bot') }),
    })
    if (!stopped.ok) throw new Error(`stop: ${stopped.status} ${await stopped.text()}`)
  }, Number(asked.get('after')))
})
server.listen(0, '127.0.0.1', () => console.log(`-e STOP_SERVER=${server.address().port}`))
