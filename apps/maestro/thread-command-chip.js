// Makes the skill and the bot `thread-command-chip.yaml` opens, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`), on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path), and has it add a task
// that ends at once, so the task has a thread. `VERIFY`: the thread's last user message is exactly
// `/<skill id> merge these`. `CLEANUP`, when the flow completes, deletes both again.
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
  if (output.skill) api('removeSkill', { id: output.skill.id })
} else if (typeof VERIFY !== 'undefined') {
  const task = api('updateBot', { id: output.bot.id }).bot.work.find((t) => t.title === output.bot.task)
  const want = `/${output.skill.id} merge these`
  // The phone's box can be empty again before the host has the message.
  for (let tries = 0; ; tries++) {
    const sent = api('history', { botId: task.thread }).entries.filter((e) => e.kind === 'user').map((e) => e.data.text)
    if (sent[sent.length - 1] === want) break
    if (tries === 60) throw new Error(`sent ${JSON.stringify(sent)}, not ${JSON.stringify(want)}`)
    const until = Date.now() + 500
    while (Date.now() < until) {} // the script has no sleep; a busy wait of at most 30 s
  }
} else {
  // Each phone's shard makes its own skill and bot on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const skill = api('installSkill', { name: `Thread Chip ${run}`, description: 'Checks the chip', instructions: 'Say hi.' }).skill
  output.skill = { id: skill.id, name: `Thread Chip ${run}` }
  const name = `Thread chip check ${run}`
  const task = `Look around ${run}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [skill.id], notify: false,
  }).bot
  output.bot = { name, id: bot.id, task }
  api('send', { botId: bot.id, text: `ADD ${task}|Done` })
}
