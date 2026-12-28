// Makes what `ended-thread-title.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): a bot whose chat starts a task that ends right
// away with a report. `CLEANUP`, when the flow completes, deletes it.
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
  output.bot = api('createBot', {
    name: `Tidier ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.title = `Tidy docs ${run}`
  api('send', { botId: output.bot.id, text: `ADD ${output.title}|done` })
}
