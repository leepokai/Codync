// Makes the chat `tool-call-titles.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`). Its agent is host/tests/fixtures/mcp_tools_agent.py (MCP_AGENT, its full path), which calls MCP tools every way agents
// title them and asks to approve one, then replies. `SEND` starts that turn (once the chat is open: a bot list showing an
// animated needs-approval row reads slowly on Android, and the agent stops waiting after five minutes). `CLEANUP` deletes
// the bot again.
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
} else if (typeof SEND !== 'undefined') {
  api('send', { botId: output.bot.id, text: 'go' })
} else {
  const name = `Tool titles ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${MCP_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
