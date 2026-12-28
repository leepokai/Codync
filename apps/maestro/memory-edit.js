// Makes the bot `memory-edit.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on the fixture agent FIXTURE_AGENT (host/tests/fixtures/instructions_agent.py, its full path). `FACT` and
// `PRESENT` check whether the bot's own MEMORY.md has that line; `CLEANUP`, when the flow completes, deletes the bot.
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
} else if (typeof FACT !== 'undefined') {
  const has = () => (api('memoryFile', { botId: output.bot.id, file: 'MEMORY.md' }).content || '').indexOf(FACT) >= 0
  let kept = has()
  for (let tries = 0; tries < 10 && String(kept) !== PRESENT; tries++) {
    const until = Date.now() + 300
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 3 s
    kept = has()
  }
  if (String(kept) !== PRESENT) throw new Error(`the bot's memory ${kept ? 'has' : 'lacks'} "${FACT}"`)
} else {
  const name = `Memory edit ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${FIXTURE_AGENT}' claude`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
