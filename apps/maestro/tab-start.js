// Fills the two pages `tab-start.yaml` scrolls, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`): a bot whose chat has 12 turns (its agent is host/tests/fixtures/history_agent.py, HISTORY_AGENT, its full
// path, which answers `Message n` with `Reply n`), and 24 threads of one more, whose agent can't start, so each ends at
// once and the rows then stand still. The newest thread, `last` made, is on top. `CLEANUP`, when the flow completes,
// deletes the bots.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const botId of output.made || []) api('deleteBot', { botId })
} else {
  const tag = String(Math.random()).slice(2, 6)
  const made = []
  // Kept after each: a run that fails half way deletes what it made.
  const make = (name, command) => {
    const { id } = api('createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false }).bot
    made.push(id)
    output.made = made
    return { name, id }
  }

  const threads = make(`Threads of ${tag}`, 'unused')
  const numbered = (n) => `Thread ${tag}-${String(n).padStart(2, '0')}`
  for (let n = 1; n <= 24; n++) api('startThread', { botId: threads.id, text: numbered(n) })
  output.threads = { first: numbered(24), last: numbered(1) }

  output.bot = make(`Chat of ${tag}`, `python3 -X utf8 -u '${HISTORY_AGENT}'`)
  const answered = (n) => api('history', { botId: output.bot.id, limit: 5 }).entries.some((e) => e.data.final && e.data.text === `Reply ${n}`)
  // One turn at a time, so each message sits above its reply.
  for (let n = 1; n <= 12; n++) {
    api('send', { botId: output.bot.id, text: `Message ${n}` })
    let tries = 0
    while (!answered(n)) {
      if (++tries > 300) throw new Error(`no reply to message ${n}`)
      const until = Date.now() + 100
      while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 30 s a turn
    }
  }
}
