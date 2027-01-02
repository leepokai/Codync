// Makes the bot `dictation-send.yaml` and `on-device-speech.yaml` dictate to, on the host the phone is paired with
// (HOST_PORT and HOST_TOKEN, passed with `-e`). Its agent is host/tests/fixtures/mode_agent.py (ECHO_AGENT, its full
// path), which repeats what it's told, so no real agent answers. `SECOND` makes another one too, `output.second`. `CLEANUP`,
// when the flow completes, deletes them again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const bot of [output.bot, output.second]) if (bot) api('deleteBot', { botId: bot.id })
} else {
  const make = () => {
    const name = `Dictation check ${Math.random().toString(36).slice(2, 6)}`
    const bot = api('createBot', {
      name, backend: 'custom', command: `python3 -X utf8 -u '${ECHO_AGENT}' --brief`, connectors: [], skills: [], notify: false,
    }).bot
    return { name, id: bot.id }
  }
  output.bot = make()
  if (typeof SECOND !== 'undefined') output.second = make()
}
