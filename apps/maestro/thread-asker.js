// Makes what `thread-asker.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): two bots, and a thread of the first that asks the
// second, whose fork hands its chat a line on it (`REPORTS:1`). `CLEANUP`, when the flow completes, deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const botId of output.bots || []) api('deleteBot', { botId })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const make = (name) => api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}' modes steer`, connectors: [], skills: [], notify: false,
  }).bot
  const asker = make(`Asker ${run}`)
  const reviewer = make(`Reviewer ${run}`)
  output.bots = [asker.id, reviewer.id]
  // The bot whose chat the flow opens, as subflows/bot-list.yaml waits for it.
  output.bot = { id: reviewer.id, name: reviewer.name }
  output.asker = asker.name
  output.title = `Fix login ${run}`
  const { taskId } = api('startThread', { botId: asker.id, text: output.title })
  api('send', { botId: asker.id, taskId, text: `BOTQ:${reviewer.id} REPORTS:1 is the redirect safe?;`, clientNonce: `ask-${run}` })
}
