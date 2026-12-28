import assert from 'node:assert/strict'
import { createServer, type RequestListener } from 'node:http'
import type { AddressInfo } from 'node:net'
import { test } from 'node:test'
import { tunnelHealth } from './ssh-tunnel-health.ts'

async function served<T>(answer: RequestListener, body: (baseURL: string) => Promise<T>): Promise<T> {
  const server = createServer(answer)
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  try {
    return await body(`http://127.0.0.1:${(server.address() as AddressInfo).port}`)
  } finally {
    server.closeAllConnections()
    server.close()
  }
}

const never = () => false

test('a tunnel through a slow jump host, over a second to answer, is up', async () => {
  let asked = 0
  const health = await served((_req, res) => {
    asked += 1
    setTimeout(() => res.end(JSON.stringify({ computerId: 'vps' })), 1_500)
  }, (url) => tunnelHealth(url, never))
  assert.deepEqual(health, { computerId: 'vps' })
  assert.equal(asked, 1, 'the slow answer is waited for, not asked again')
})

test('a tunnel whose ssh is still signing in is asked again until it answers', async () => {
  let asked = 0
  const health = await served((_req, res) => {
    asked += 1
    if (asked < 3) res.destroy()
    else res.end('{"computerId":"vps"}')
  }, (url) => tunnelHealth(url, never, { tunnelMs: 10_000, questionMs: 5_000, pauseMs: 5 }))
  assert.deepEqual(health, { computerId: 'vps' })
})

test('a tunnel that never answers is given up once its time is over', async () => {
  const health = await served(() => {}, (url) => tunnelHealth(url, never, { tunnelMs: 60, questionMs: 40, pauseMs: 5 }))
  assert.equal(health, null)
})

test('a question under way ends at once when the user disconnects or ssh exits', async () => {
  let ended = false
  const started = Date.now()
  const health = await served(() => { ended = true }, (url) => tunnelHealth(url, () => ended))
  assert.equal(health, null)
  assert.ok(Date.now() - started < 5_000, 'well before the question would time out')
})
