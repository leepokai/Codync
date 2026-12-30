// Makes the group `edit-group.yaml` changes from the phone, and its two bots, on the host the phone is paired with (HOST_PORT
// and HOST_TOKEN, passed with `-e`). `SAVED`, a name, checks what the phone's Save left there; `CLEANUP`, when the flow
// completes, deletes what is left.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const id of output.made || []) try { api('deleteBot', { botId: id }) } catch (gone) { console.log(gone) }
} else if (typeof SAVED !== 'undefined') {
  // An update that changes nothing answers with the group as the host has it.
  const { name, members } = api('updateBot', { id: output.made[0] }).bot
  if (name !== SAVED) throw new Error(`the host has the name ${JSON.stringify(name)}`)
  if (JSON.stringify(members) !== JSON.stringify(output.made.slice(1))) throw new Error(`the host has the members ${members}`)
} else {
  // Each phone's shard makes its own group on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const bots = ['Writer', 'Tester'].map((name) => api('createBot', {
    name: `${name} ${run}`, backend: 'custom', command: 'true', connectors: [], skills: [], notify: false,
  }).bot)
  const group = api('createBot', { name: `Notes ${run}`, kind: 'group', members: bots.map((bot) => bot.id) }).bot
  output.made = [group.id, ...bots.map((bot) => bot.id)]
  output.bot = { name: group.name } // what subflows/bot-list.yaml waits for
  output.name = `${group.name} for both phones, the desktop app and the website`
  output.tester = bots[1].name
}
