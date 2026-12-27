// Makes the bot `mode-waits.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), on host/tests/fixtures/mode_switch_agent.py (MODE_AGENT, its full path): its turn runs in Manual until it is
// stopped, and Accept edits is picked meanwhile. `STEP=applied` waits for the reply of the turn that went on in Accept edits; `CLEANUP`,
// when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const until = (what, found) => {
  for (let tries = 0; !found(); tries++) {
    if (tries === 40) throw new Error(`timed out waiting for ${what}`)
    const stop = Date.now() + 500
    while (Date.now() < stop) {} // ponytail: the script has no sleep; a busy wait of at most 20 s
  }
}
const said = (id, found) => api('history', { botId: id }).entries.some(found)

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STEP !== 'undefined') {
  until('the turn to go on in Accept edits', () => said(output.bot.id, (e) => e.kind === 'agent' && e.data.text === 'finished in acceptEdits'))
} else {
  const name = `Mode check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${MODE_AGENT}'`, mode: 'default', connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  api('send', { botId: bot.id, text: 'WORK' })
  until('the turn to run', () => said(bot.id, (e) => e.kind === 'tool'))
  api('updateBot', { id: bot.id, mode: 'acceptEdits' })
}
