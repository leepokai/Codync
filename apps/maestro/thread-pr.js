// Makes the bot `thread-pr.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path), and has it add a task that ends at once.
// `LINK`: writes a pull request's link to the task's thread, whose reply repeats it, so the turn's end ties the thread
// to that pull request (looked up with the host computer's `gh`). `CLEANUP`, when the flow completes, deletes the bot.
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
} else if (typeof LINK !== 'undefined') {
  const task = api('updateBot', { id: output.bot.id }).bot.work.find((t) => t.title === output.bot.task)
  api('send', { botId: output.bot.id, taskId: task.id, text: 'Opened https://github.com/leepokai/Codync/pull/684' })
} else {
  // Each phone's shard makes its own bot on the one host, so each task has a name of its own.
  const id = Math.random().toString(36).slice(2, 6)
  const name = `PR check ${id}`
  const task = `Ship the fix ${id}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id, task }
  api('send', { botId: bot.id, text: `ADD ${task}|Done` })
}
