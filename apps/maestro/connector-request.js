// Makes the bot `connector-request.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), after connector-detail.js picked the connector. Its agent is host/tests/fixtures/connection_request_agent.py
// (REQUEST_AGENT, its full path), which asks for that connector with request_connection, so the chat shows its card.
// `CLEANUP`, when the flow completes, deletes the bot and any copy of the connector.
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
  if (output.connector) {
    for (const c of api('connectors', {}).items.filter((c) => c.registryName === output.connector.name)) api('removeConnector', { id: c.id })
  }
} else {
  const name = `Connection request ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${REQUEST_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  api('send', { botId: bot.id, text: `REQUEST ${output.connector.name}` })
}
