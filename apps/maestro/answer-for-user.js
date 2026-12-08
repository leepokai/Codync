// A thread's choice card the bot answers for the user (docs/features/work.md, Answering a card for the user), on the
// paired worktree sandbox only. HOST_TOKEN comes from the test harness; never log it. TASK_AGENT is the absolute path to
// host/tests/fixtures/work_agent.py: `ADD Pick one|ASK` has its thread ask on a card, `ANSWER Pick one|2|for` has the
// chat answer it for the user (`answer_thread` with `forUser`).
const healthResponse = http.get(`http://127.0.0.1:${HOST_PORT}/health`)
if (healthResponse.status !== 200 || json(healthResponse.body).environment !== 'dev') {
  throw new Error('Answer-for-user checks require an isolated dev host')
}
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method} failed: HTTP ${res.status}`)
  return json(res.body)
}
const card = () => api('history', { botId: output.bot.id }).entries.filter((e) => e.data.decision === true).pop()

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) {
    api('stopWork', { botId: output.bot.id })
    api('deleteBot', { botId: output.bot.id })
  }
} else if (typeof ANSWER !== 'undefined') {
  api('send', { botId: output.bot.id, text: 'ANSWER Pick one|2|for' })
} else if (typeof VERIFY !== 'undefined') {
  const answered = card()
  if (!answered || answered.data.status !== 'answered' || answered.data.selected !== 'B') {
    throw new Error('The card was not answered for the user')
  }
  if (!answered.data.forUser || !answered.data.forUser.message) throw new Error('The card does not say it was for the user')
} else {
  const name = `Answer for you ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  api('send', { botId: bot.id, text: 'ADD Pick one|ASK' })
}
