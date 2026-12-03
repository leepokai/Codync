// Sets up `bot-thread-status.yaml` on a `--cdp` sandbox (HOST_PORT and HOST_TOKEN, passed with `-e`;
// docs/guides/test-stack.md): a bot on the stand-in Devin whose routine's run fails (`[fail]`), a thread the bot
// started. `ENABLED` sets the host's Show bot threads' status the way another device does; `EXPECT` waits until the
// host has it so (switched from the phone); `CLEANUP` deletes the bot and puts the switch back as it was.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** Waits until `check()` holds, for at most 90 s. */
const until = (check, what) => {
  for (let tries = 0; tries < 450; tries++) {
    if (check()) return
    const end = Date.now() + 200
    while (Date.now() < end) {} // ponytail: the script has no sleep; a busy wait of at most 90 s
  }
  throw new Error(what)
}

const shown = () => api('hello', {}).botThreadStatus

if (typeof CLEANUP !== 'undefined') {
  if (output.botId) try { api('deleteBot', { botId: output.botId }) } catch (e) {}
  if (output.wasShown !== undefined) api('setBotThreadStatus', { enabled: output.wasShown })
} else if (typeof ENABLED !== 'undefined') {
  api('setBotThreadStatus', { enabled: ENABLED === 'true' })
} else if (typeof EXPECT !== 'undefined') {
  until(() => shown() === (EXPECT === 'true'), `the host has Show bot threads' status ${shown()}, not ${EXPECT}`)
} else {
  output.wasShown = shown()
  if (output.wasShown === undefined) throw new Error('this host has no Show bot threads\' status')
  api('setBotThreadStatus', { enabled: false })
  const tag = `bts${Math.random().toString(36).slice(2, 6)}`
  output.title = `${tag} check`
  const { bot } = api('createBot', { name: `${tag} bot`, backend: 'devin', connectors: [], skills: [], notify: false })
  output.botId = bot.id
  const { routine } = api('saveRoutine', { botId: bot.id, name: output.title, instruction: '[fail] Report', triggers: [{ type: 'webhook' }] })
  api('runRoutine', { botId: bot.id, id: routine.id })
  const run = () => (api('updateBot', { id: bot.id }).bot.work || [])[0] || {}
  until(() => run().status === 'failed' && run().origin === 'bot', `the run is ${run().status}, started by ${run().origin}`)
}
