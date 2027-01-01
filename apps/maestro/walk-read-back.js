// Makes what `walk-read-back.yaml` reads, on the host the phone is paired with: a bot with a long chat and a long thread,
// and another bot. Its agent is host/tests/fixtures/history_agent.py (HISTORY_AGENT). `CLEANUP` deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const rest = (ms) => {
  const until = Date.now() + ms
  while (Date.now() < until) {} // the script has no sleep
}

if (typeof CLEANUP !== 'undefined') {
  for (const botId of output.bots || []) api('deleteBot', { botId })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const make = (name) => api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${HISTORY_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  const reader = make(`Reader ${run}`)
  const other = make(`Other ${run}`)
  output.bots = [reader.id, other.id]
  output.bot = { id: reader.id, name: reader.name }
  output.other = other.name
  const awaitReply = (botId, n) => {
    for (let tries = 0; tries < 300; tries++) {
      rest(100)
      if (api('history', { botId, limit: 5 }).entries.some((e) => e.data.final && e.data.text === `Reply ${n}`)) return
    }
    throw new Error(`no reply to message ${n}`)
  }
  for (let n = 1; n <= 24; n++) {
    api('send', { botId: reader.id, text: `Message ${n}` })
    awaitReply(reader.id, n)
  }
  api('send', { botId: other.id, text: 'Message 1' })
  awaitReply(other.id, 1)
  const { taskId } = api('startThread', { botId: reader.id, text: `Long thread ${run}, Message 1` })
  output.thread = `Long thread ${run}`
  for (let n = 2; n <= 16; n++) {
    rest(1500)
    api('send', { botId: reader.id, taskId, text: `Message ${n}`, clientNonce: `walk-${run}-${n}` })
  }
}
