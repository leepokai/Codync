// Makes the bot `model-effort.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): a bot on Claude Code left on its default model, whose catalog lists Effort and Fast mode. `STEP=effort` waits
// (after the save delay with `SETTLE`) for the bot's `modelOptions.effort` to be `EFFORT` (unset: no override),
// `STEP=fast` for `fastMode` to be true; `CLEANUP`, when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

const waitFor = (what, read, want) => {
  for (let tries = 0; ; tries++) {
    const got = read(api('updateBot', { id: output.bot.id }).bot)
    if (got === want) return
    if (tries === 20) throw new Error(`the bot's ${what} is still ${got}`)
    const stop = Date.now() + 500
    while (Date.now() < stop) {} // the script has no sleep; a busy wait of at most 10 s
  }
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STEP !== 'undefined' && STEP === 'effort') {
  // SETTLE: wait past the save delay first, so a level picked by mistake has reached the host.
  if (typeof SETTLE !== 'undefined') { const stop = Date.now() + 3000; while (Date.now() < stop) {} }
  waitFor('effort', (bot) => (bot.modelOptions || {}).effort || null, typeof EFFORT !== 'undefined' ? EFFORT : null)
} else if (typeof STEP !== 'undefined' && STEP === 'fast') {
  waitFor('Fast mode', (bot) => bot.fastMode === true, true)
} else {
  const name = `Effort check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', { name, backend: 'claude', connectors: [], skills: [], notify: false }).bot
  output.bot = { name, id: bot.id }
}
