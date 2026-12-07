// Makes the bot `memory-settings.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), on the fixture agent FIXTURE_AGENT (host/tests/fixtures/instructions_agent.py, its full path). `FIELD` (dotted for a field inside one) and `STORED` check the host keeps that memory setting; `CLEANUP`, when the flow completes,
// deletes the bot again.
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
} else if (typeof STORED !== 'undefined') {
  // An update that changes nothing answers with the bot as the host keeps it.
  let kept
  for (let tries = 0; tries < 10 && String(kept) !== STORED; tries++) {
    const until = Date.now() + 300
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 3 s
    // A dotted field reads inside the setting (`dreamAgent.backend`).
    kept = FIELD.split('.').reduce((value, key) => (value == null ? value : value[key]), api('updateBot', { id: output.bot.id }).bot)
  }
  if (String(kept) !== STORED) throw new Error(`the host keeps ${FIELD} ${kept}, not ${STORED}`)
} else {
  const name = `Memory check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    // On Claude Code, whose own memory Codync can switch; the fixture never starts, as nothing is sent.
    name, backend: 'claude', command: `python3 -X utf8 -u '${FIXTURE_AGENT}' claude`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
