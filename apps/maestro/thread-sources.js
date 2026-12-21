// Makes what `thread-sources.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// on host/tests/fixtures/work_agent.py (TASK_AGENT, its full path): a bot in Bypass with a thread the user started, and an
// outside app at Ask that writes to it (`SEND`), whose turn the host holds to Ask and so asks with a card. `CLEANUP`, when
// the flow completes, deletes the bot and revokes the app.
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
  api('agentCall', {
    agent: { kind: 'codex', session: `sources-${output.run}`, process: '1-e2e', cwd: '/work/api' },
    mcpToken: output.app.token, name: 'thread_send',
    arguments: { botId: output.bot.id, taskId: output.bot.taskId, message: `PERMISSION PERM_ALWAYS ${output.run}` },
  })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  output.run = run
  const bot = api('createBot', {
    name: `Sources ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}' modes steer`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { id: bot.id, name: bot.name, title: `CHATQ:Keep it ${run}?; Fix login` }
  api('updateBot', { id: bot.id, mode: 'bypassPermissions' })
  const made = api('mcpClientCreate', { label: `Cursor ${run}`, access: 'ask', scopes: ['threads', 'allThreads'] })
  output.app = { id: made.client.id, token: made.token, label: `Cursor ${run}` }
  output.bot.taskId = api('startThread', { botId: bot.id, text: output.bot.title }).taskId
}
