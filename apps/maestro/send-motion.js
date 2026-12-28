// Makes the bot `send-motion.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), and fills its chat past one screen so a send has somewhere to go back down to. Its agent is
// host/tests/fixtures/steer_agent.py (STEER_AGENT, its full path) in `plain` mode, which answers each turn after a
// second. `CLEANUP`, when the flow completes, deletes the bot again.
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
  const name = `Send check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${STEER_AGENT}' plain 1`, connectors: [], skills: [], notify: false,
  }).bot
  // Queued behind each other, they're taken one turn at a time: the chat fills while the flow opens it.
  for (let i = 1; i <= 12; i++) api('send', { botId: bot.id, text: `Earlier ${i}\nwith a second line` })
  output.bot = { name, id: bot.id }
}
