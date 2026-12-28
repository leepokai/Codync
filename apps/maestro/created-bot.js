// Makes what `created-bot.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// on host/tests/fixtures/team_agent.py (TASK_AGENT, its full path): a bot that manages the team, whose chat creates
// another one. STEP `delete` deletes the new bot; `cleanup`, when the flow completes, both.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
/** Deletes the bot the manager's `Created bot …` line names, once. */
const deleteMade = () => {
  const line = api('history', { botId: output.bot.id }).entries.find((e) => e.data.createdBotId)
  if (line && !output.gone) api('deleteBot', { botId: line.data.createdBotId })
  output.gone = !!line
}

const step = typeof STEP === 'undefined' ? 'make' : STEP
if (step === 'delete') deleteMade()
else if (step === 'cleanup') {
  if (output.bot) {
    deleteMade()
    api('deleteBot', { botId: output.bot.id })
  }
} else {
  const run = Math.random().toString(36).slice(2, 6)
  output.made = `Analyst ${run}`
  output.bot = api('createBot', {
    name: `Head ${run}`, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  api('updateBot', { id: output.bot.id, manageTeam: true })
  api('send', { botId: output.bot.id, text: `MANAGE create_bot ${JSON.stringify({ name: output.made })}` })
}
