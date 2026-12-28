// Makes the bot `lead-agent.yaml` gives the lead's role on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`). `LEADS`: whether the host must say it leads; `CLEANUP`, when the flow completes, deletes it.
const api = (method, body) => http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
  headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
  body: JSON.stringify(body),
})
const ok = (res, method) => {
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof LEADS !== 'undefined') {
  // An update with nothing to change reads the bot back.
  const leads = ok(api('updateBot', { id: output.bot.id }), 'updateBot').bot.lead === true
  if (leads !== (LEADS === 'true')) throw new Error(`${output.bot.name} leads: ${leads}`)
} else {
  const name = `Lead check ${maestro.platform} ${Math.random().toString(36).slice(2, 6)}`
  const id = ok(api('createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [], notify: false }), 'createBot').bot.id
  output.bot = { name, id }
}
