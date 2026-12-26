// Makes what `thread-sources.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): a bot in Bypass with a delegated thread, and an
// outside app with a thread of its own there in Bypass, whose work it gives new words it holds to Ask itself (`SEND`), whose
// turn so asks with a card. `CLEANUP`, when the flow completes, deletes the bot and revokes the app.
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
  if (output.app) api('mcpClientRevoke', { id: output.app.id })
} else if (typeof SEND !== 'undefined') {
  const call = (name, args) => api('agentCall', {
    agent: { kind: 'codex', session: `sources-${output.run}`, process: '1-e2e', cwd: '/work/api' },
    mcpToken: output.app.token, name, arguments: args,
  })
  const { thread } = call('thread_launch', {
    botId: output.bot.id, message: output.app.task, mode: 'bypassPermissions', approval: 'allow',
  })
  call('thread_wait', { botId: thread.botId, taskId: thread.taskId, timeoutSecs: 30 })
  call('thread_update', {
    botId: thread.botId, taskId: thread.taskId, text: `PERMISSION PERM_ALWAYS ${output.run}`, accessLimit: 'ask',
  })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  output.run = run
  const bot = api('createBot', {
    name: `Sources ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}' modes steer`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { id: bot.id, name: bot.name, title: `Keep it ${run}` }
  api('updateBot', { id: bot.id, mode: 'bypassPermissions' })
  const made = api('mcpClientCreate', { label: `Cursor ${run}`, access: 'allow', scopes: ['threads', 'allThreads'] })
  output.app = { id: made.client.id, token: made.token, label: `Cursor ${run}`, task: `Rename it ${run}` }
  api('send', { botId: bot.id, text: `ADD ${output.bot.title}|CHATQ:Keep it?; Fix login` })
}
