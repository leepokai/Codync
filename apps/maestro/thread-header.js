// Makes the bot `thread-header.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path) standing in for Claude Code, whose plan Claude's
// status line reads (5-hour 12%, weekly 42%): one task whose thread reports its context 88% full and ends, and one that
// holds until it is stopped. `STOP`: stops the held one, so its header offers Try again.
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
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STOP !== 'undefined') {
  const task = api('updateBot', { id: output.bot.id }).bot.work.find((t) => t.title === output.bot.held)
  api('stopWork', { botId: output.bot.id, taskId: task.id })
} else {
  // Each phone's shard makes its own bot on the one host, so each task has a name of its own.
  const id = String(Math.random()).slice(2, 6)
  const task = `Refactor the store ${id}`
  const held = `Draft the migration ${id}`
  const name = `Header check ${id}`
  const bot = api('createBot', {
    name, backend: 'claude', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [],
    notify: false,
  }).bot
  // The ring shows only an agent whose usage is shown: another flow or spec may have hidden Claude's.
  api('setUsageShown', { id: 'claude', shown: true })
  // Claude Code's status line: what its plan has used, for an hour more (the ring's reading).
  const resets_at = Math.floor(Date.now() / 1000) + 3600
  const usage = http.post(`http://127.0.0.1:${HOST_PORT}/ingest/statusline`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ rate_limits: { five_hour: { used_percentage: 12, resets_at }, seven_day: { used_percentage: 42, resets_at } } }),
  })
  if (usage.status !== 204) throw new Error(`statusline: ${usage.status} ${usage.body}`)
  output.bot = { id: bot.id, name, task, held, renamed: `Split the store ${id}`, renamedInRow: `Store split ${id}` }
  api('send', { botId: bot.id, text: `ADD ${task}|CONTEXT:176000/200000` })
  api('send', { botId: bot.id, text: `ADD ${held}|HOLD:${id}` })
}
