// Makes what `conversation-card.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): a bot whose thread asks it something, for which the
// bot's side of their conversation puts a choice card up (`DECIDE`). `CLEANUP`, when the flow completes, deletes it.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const { bot } = api('createBot', {
    name: `Shipper ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  })
  output.bot = { id: bot.id, name: bot.name }
  output.title = `Ship login ${run}`
  api('send', { botId: bot.id, text: `ADD ${output.title}|CHATQ:DECIDE may I deploy?;`, clientNonce: `card-${run}` })
}
