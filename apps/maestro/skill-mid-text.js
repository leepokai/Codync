// Makes the bot `skill-mid-text.yaml` opens, with one skill on, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`). `CLEANUP`, when the flow completes, deletes both again.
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
  if (output.skill) api('removeSkill', { id: output.skill.id })
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const skill = api('installSkill', { name: `Mid Skill ${run}`, description: 'Checks the mid-text list', instructions: 'Say hi.' }).skill
  output.skill = { name: skill.name, id: skill.id }
  const name = `Mid check ${run}`
  const bot = api('createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [skill.id], notify: false }).bot
  output.bot = { name, id: bot.id }
}
