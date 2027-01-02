// Makes the bot whose chat `tab-start.yaml` scrolls, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), and gives it 12 turns. Its agent is host/tests/fixtures/history_agent.py (HISTORY_AGENT, its full path), which
// answers `Message n` with `Reply n`. `CLEANUP`, when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else {
  const name = `Chat of ${String(Math.random()).slice(2, 6)}`
  const command = `python3 -X utf8 -u '${HISTORY_AGENT}'`
  const { id: botId } = api('createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false }).bot
  output.bot = { name, id: botId }
  const answered = (n) => api('history', { botId, limit: 5 }).entries.some((e) => e.data.final && e.data.text === `Reply ${n}`)
  // One turn at a time, so each message sits above its reply.
  for (let n = 1; n <= 12; n++) {
    api('send', { botId, text: `Message ${n}` })
    let tries = 0
    while (!answered(n)) {
      if (++tries > 300) throw new Error(`no reply to message ${n}`)
      const until = Date.now() + 100
      while (Date.now() < until) {} // the script has no sleep; a busy wait of at most 30 s a turn
    }
  }
}
