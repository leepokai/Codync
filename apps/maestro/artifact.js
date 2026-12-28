// Makes the bot `artifact.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`).
// Its agent is host/tests/fixtures/artifact_agent.py (ARTIFACT_AGENT, its full path), which publishes the artifact
// "Bottom report" through the real chat MCP when told `bottom-artifact`. `CLEANUP`, when the flow completes, deletes it.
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
} else {
  const name = `Artifact check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${ARTIFACT_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  api('send', { botId: bot.id, text: 'bottom-artifact' })
}
