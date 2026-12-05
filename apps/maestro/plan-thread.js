// Makes the bot `plan-thread.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), and opens a plan thread with it (`startThread` with `plan`). Its agent is host/tests/fixtures/work_agent.py
// (TASK_AGENT, its full path): `PLAN:save` saves a plan ("Fix the login") and `PLAN:propose` raises the start card. The
// script waits until the plan's row has both. `CLEANUP`, when the flow completes, stops the bot's work and deletes it.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) {
    api('stopWork', { botId: output.bot.id })
    api('deleteBot', { botId: output.bot.id })
  }
} else {
  const name = `Plan check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  const { taskId } = api('startThread', { botId: bot.id, text: 'Login PLAN:save PLAN:propose', plan: true })
  // An update that changes nothing answers with the bot as the host has it.
  let ready = false
  for (let tries = 0; tries < 200 && !ready; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 20 s
    const row = (api('updateBot', { id: bot.id }).bot.work || []).find((w) => w.id === taskId)
    ready = !!(row && row.planDoc && row.startCard)
  }
  if (!ready) throw new Error('the plan was never saved and proposed')
}
