// Makes the group `group-task.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): one member on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path), whose room turn calls add_task on an
// `ADD <title>|<brief>` line, and whose task's thread is done at once; the flow goes on once its report is in both chats.
// `CLEANUP`, when the flow completes, deletes both.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** Waits until `check()` holds, for at most 90 s. */
const until = (check, what) => {
  for (let tries = 0; tries < 450; tries++) {
    if (check()) return
    const end = Date.now() + 200
    while (Date.now() < end) {} // the script has no sleep; a busy wait of at most 90 s
  }
  throw new Error(what)
}

if (typeof CLEANUP !== 'undefined') {
  for (const id of output.made || []) api('deleteBot', { botId: id })
} else {
  // Each phone's shard makes its own group on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const member = api('createBot', {
    name: `Crew ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [],
    notify: false,
  }).bot
  const group = api('createBot', { name: `Room ${run}`, kind: 'group', members: [member.id] }).bot
  output.made = [group.id, member.id]
  output.group = group.name
  output.title = `Docs pass ${run}`
  api('send', { botId: group.id, text: `@Crew ${run}\nADD ${output.title}|done` })
  // While they work, their rows trade places in the list, and a tap on one lands on the other.
  const reported = (botId) => api('history', { botId, limit: 20 }).entries.some((e) => e.kind === 'agent' && e.data.text?.startsWith('Relayed: '))
  until(() => output.made.every((id) => reported(id) && api('updateBot', { id }).bot.status === 'idle'), 'the report never came back')
}
