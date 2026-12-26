// Makes the bot `thread-resend.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`). Its agent is host/tests/fixtures/relay_agent.py (FIXTURE_AGENT, its full path): its first prompt fails with a
// provider's error partway through a reply, the next one goes on until it is stopped. `THREAD` starts a thread with those
// words; `CLEANUP`, when the flow completes, stops the bot's work and deletes it.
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
} else if (typeof THREAD !== 'undefined') {
  api('startThread', { botId: output.bot.id, text: THREAD })
} else {
  const tag = Math.random().toString(36).slice(2, 8)
  const name = `Resend check ${tag}`
  // Printed into the bot's workspace, where the agent runs, the first time it starts.
  const fails = '{\\"code\\": -32603, \\"message\\": \\"Internal error: API Error: Server error mid-response\\", \\"data\\": {\\"errorKind\\": \\"server_error\\"}}'
  const once = `[ -e primary.stuck ] || { touch primary.stuck; echo '${fails}' > primary.error_once.json; }`
  api('setAutoResend', { enabled: true })
  const bot = api('createBot', {
    name, backend: 'custom', connectors: [], skills: [], notify: false,
    // The tag makes it an agent of this run's own: one that failed within the hour rests longer than a minute.
    command: `sh -c "${once}; exec python3 -X utf8 -u '${FIXTURE_AGENT}' primary ${tag}"`,
  }).bot
  output.bot = { name, id: bot.id, task: `Tidy the docs ${tag}` }
}
