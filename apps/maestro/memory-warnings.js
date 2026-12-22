// Makes the bot `memory-warnings.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), on the fixture agent FIXTURE_AGENT, with two notes the host saves with a warning: `deploy.md`, past the
// recommended 2,000 tokens, and `plain.md`, with no description. `CLEANUP`, when the flow completes, deletes the bot.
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
  const name = `Memory warnings ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${FIXTURE_AGENT}' claude`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  let long = '---\ndescription: How deploys run\n---\n'
  for (let i = 0; i < 160; i++) long += 'Deploys go through the staging step first and then production. '
  api('saveMemoryFile', { botId: bot.id, file: 'deploy.md', content: long })
  api('saveMemoryFile', { botId: bot.id, file: 'plain.md', content: 'Just a line with no frontmatter.\n' })
}
