// Makes the bot `root-tab-bar.yaml` opens, and a newer one that stands above it in the list, on the host the phone is
// paired with (HOST_PORT and HOST_TOKEN, passed with `-e`). No agent runs. `CLEANUP`, when the flow completes, deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const botId of output.made || []) api('deleteBot', { botId })
} else {
  const tag = Math.random().toString(36).slice(2, 6)
  const make = (name) => api('createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false }).bot.id
  output.bot = { name: `Tab bar check ${tag}` }
  output.made = [make(output.bot.name)]
  output.made = [...output.made, make(`Newer bot ${tag}`)]
}
