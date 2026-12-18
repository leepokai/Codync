// Makes the long chat `chat-keyboard.yaml` opens the keyboard over, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`). Its agent is host/tests/fixtures/history_agent.py (HISTORY_AGENT, its full path), which
// answers `Message n` with `Reply n` at once. `SEND` sends one more message and waits for its reply, `CLEANUP`, when
// the flow completes, deletes the bot again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

// Waits until `Reply n` is in the bot's history (the script has no sleep).
const awaitReply = (n) => {
  for (let tries = 0; tries < 100; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: a busy wait of at most 10 s a turn
    if (api('history', { botId: output.bot.id, limit: 5 }).entries.some((e) => e.data.final && e.data.text === `Reply ${n}`)) return
  }
  throw new Error(`no reply to message ${n}`)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof SEND !== 'undefined') {
  api('send', { botId: output.bot.id, text: `Message ${SEND}` })
  awaitReply(SEND)
} else {
  const name = `Keyboard check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${HISTORY_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  // One turn at a time, so each message sits above its reply: 120 messages, several screens.
  for (let n = 1; n <= 60; n++) {
    api('send', { botId: bot.id, text: `Message ${n}` })
    awaitReply(n)
  }
}
