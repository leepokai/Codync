// Makes the two bots `icon-badge.yaml` reads, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`), each with a permission card waiting on the user, from the stand-in Devin
// (host/tests/fixtures/bin/devin: `[ask]` asks first; only a `--cdp` sandbox has it). `ANSWER`, a bot's index, answers
// that bot's card through the API, as another device would. `CLEANUP`, when the flow completes, deletes the bots again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

const wait = (what, done) => {
  for (let tries = 0; tries < 100; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 10 s
    const found = done()
    if (found) return found
  }
  throw new Error(what)
}

const card = (botId) =>
  api('history', { botId, limit: 10 }).entries.find((e) => e.kind === 'permission' && e.data.status === 'pending')

if (typeof CLEANUP !== 'undefined') {
  for (const bot of output.bots || []) api('deleteBot', { botId: bot.id })
} else if (typeof ANSWER !== 'undefined') {
  const bot = output.bots[Number(ANSWER)]
  api('respondPermission', { entryId: card(bot.id).id, optionId: 'allow' })
  wait('the card was never answered', () => !card(bot.id))
} else {
  const tag = Math.random().toString(36).slice(2, 6)
  output.bots = ['One', 'Two'].map((n) => {
    const name = `Badge ${n} ${tag}`
    const bot = api('createBot', { name, backend: 'devin', connectors: [], skills: [], notify: false }).bot
    return { name, id: bot.id }
  })
  for (const bot of output.bots) {
    api('send', { botId: bot.id, text: '[ask] tidy the notes' })
    wait('the bot never asked', () => card(bot.id))
  }
}
