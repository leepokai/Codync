// Makes the bot `hidden-section.yaml` finds in the Bots list's Hidden section, hidden on the host the phone is paired
// with (HOST_PORT and HOST_TOKEN, passed with `-e`). `SHOWN`: the host must have it shown again; `CLEANUP`, when the flow
// completes, deletes it.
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
} else if (typeof SHOWN !== 'undefined') {
  // An update with nothing to change reads the bot back.
  if (ok(api('updateBot', { id: output.bot.id }), 'updateBot').bot.hidden) throw new Error(`${output.bot.name} is still hidden`)
} else {
  // One name per phone: the run shards the flow over both at once, against one host.
  const name = `Hidden check ${maestro.platform} ${Math.random().toString(36).slice(2, 6)}`
  const id = ok(api('createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [], notify: false }), 'createBot').bot.id
  ok(api('updateBot', { id, hidden: true }), 'updateBot')
  output.bot = { name, id }
}
