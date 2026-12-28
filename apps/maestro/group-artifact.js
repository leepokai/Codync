// Makes the group `group-artifact.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): one member on host/tests/fixtures/artifact_agent.py (ARTIFACT_AGENT, its full path), which shares notes.txt
// (`share-file`) and publishes "Weekly report" (`make-artifact`) from its chat in the group. `SEND` sends that message
// to the group; `CLEANUP`, when the flow completes, deletes both.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const id of output.made || []) api('deleteBot', { botId: id })
} else if (typeof SEND !== 'undefined') {
  api('send', { botId: output.made[0], text: SEND })
} else {
  // Each phone's shard makes its own group on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const member = api('createBot', {
    name: `Maker ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${ARTIFACT_AGENT}'`, connectors: [], skills: [],
    notify: false,
  }).bot
  const group = api('createBot', { name: `Studio ${run}`, kind: 'group', members: [member.id] }).bot
  output.made = [group.id, member.id]
  output.group = group.name
}
