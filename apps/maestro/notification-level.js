// Makes the bot `notification-level.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`); `EXPECT` waits until the host has that notification level on it; `CLEANUP` deletes it.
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
} else if (typeof EXPECT !== 'undefined') {
  // The editor saves on its own, a moment after the pick.
  let level
  for (let tries = 0; tries < 300 && level !== EXPECT; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 30 s
    level = api('updateBot', { id: output.bot.id }).bot.notificationLevel
  }
  if (level !== EXPECT) throw new Error(`the bot's notification level is ${level}, not ${EXPECT}`)
} else {
  const name = `Level check ${Math.random().toString(36).slice(2, 6)}`
  output.bot = api('createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [] }).bot
}
