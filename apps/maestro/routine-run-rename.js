// Makes the bot `routine-run-rename.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), and runs its routine once. Its agent is host/tests/fixtures/work_agent.py (TASK_AGENT, its full path).
// `CLEANUP`, when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.run) api('deleteBot', { botId: output.run.botId })
} else {
  // Each phone's shard makes its own bot on the one host, and finds its run by the tag every name of it holds.
  const tag = `rr${Math.random().toString(36).slice(2, 6)}`
  const { bot } = api('createBot', {
    name: `Digest bot ${tag}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  })
  output.run = { botId: bot.id, tag, title: `Digest ${tag}`, renamedInRow: `Monday ${tag}`, renamed: `Tuesday ${tag}` }
  const { routine } = api('saveRoutine', { botId: bot.id, name: output.run.title, instruction: 'Report', triggers: [{ type: 'webhook' }] })
  api('runRoutine', { botId: bot.id, id: routine.id })
  const ended = () => (api('updateBot', { id: bot.id }).bot.work || []).some((t) => t.title === output.run.title && t.thread && t.status === 'done')
  for (let tries = 0; !ended(); tries++) {
    if (tries === 150) throw new Error('the run never ended')
    const until = Date.now() + 200
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 30 s
  }
}
