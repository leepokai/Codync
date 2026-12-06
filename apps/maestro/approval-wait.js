// Makes the bot `approval-wait.yaml` opens, on the paired worktree sandbox only (HOST_PORT and HOST_TOKEN, passed with
// `-e`; never log the token). Its agent is host/tests/fake_agent.py (FAKE_AGENT, its full path); the flow never messages
// it. `EXPECT` (`on:at`, e.g. `true:35`) checks the bot's `limits.approvalWait` as the host saved it, waiting up to 10 s
// for the app's save; `CLEANUP`, when the flow completes, deletes the bot again.
const health = http.get(`http://127.0.0.1:${HOST_PORT}/health`)
if (health.status !== 200 || json(health.body).environment !== 'dev') {
  throw new Error('approval-wait needs an isolated dev host')
}
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method} failed: HTTP ${res.status}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof EXPECT !== 'undefined') {
  const [on, at] = EXPECT.split(':')
  let saved
  for (let tries = 0; tries < 50; tries++) {
    // An update that changes nothing answers with the bot as the host has it.
    saved = (api('updateBot', { id: output.bot.id }).bot.limits || {}).approvalWait
    if (saved && String(saved.on) === on && String(saved.at) === at) break
    const until = Date.now() + 200
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 10 s
  }
  if (!saved || String(saved.on) !== on || String(saved.at) !== at) {
    throw new Error(`approvalWait is ${JSON.stringify(saved)}, expected ${EXPECT}`)
  }
} else {
  const name = `Approval wait ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${FAKE_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
