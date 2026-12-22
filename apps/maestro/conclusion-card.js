// Makes what `conclusion-card.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): two bots, the first asking the second, and each
// side concluding with twelve lines about "Review" (`REPORTS:12`), long enough to fold. `DROP` deletes their conversation;
// `CLEANUP`, when the flow completes, deletes them all.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

const drop = (botId) => {
  const link = api('history', { botId, limit: 50 }).entries.find((e) => e.data.conversation)
  if (link) api('deleteBot', { botId: link.data.conversation.id })
}

if (typeof CLEANUP !== 'undefined') {
  const made = output.made || []
  if (made.length && !output.dropped) drop(made[0])
  for (const id of made) api('deleteBot', { botId: id })
} else if (typeof DROP !== 'undefined') {
  drop(output.made[0])
  output.dropped = true
} else {
  // Each phone's shard makes its own pair on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const make = (name) => api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  const sender = make(`Asker ${run}`)
  const receiver = make(`Reviewer ${run}`)
  output.made = [sender.id, receiver.id]
  output.bot = sender // subflows/bot-list.yaml waits for it
  output.sender = sender.name
  output.receiver = receiver.name
  api('send', { botId: sender.id, text: `MESSAGE ${receiver.id}|REPORTS:12 is the release ready?` })
}
