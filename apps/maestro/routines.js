// Makes the bot `routines.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// with a daily routine working in a folder of its own (/tmp), one the bot set up (an interval) and a webhook one. No agent
// runs. `CHECK_SAVED` checks the daily one became weekly on Wednesdays in Asia/Tokyo with a 30-minute timeout, back on the
// bot's folder; `CHECK_CREATED` that the one made with + is there; `CLEANUP`, when the flow completes, deletes the bot.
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
} else if (typeof CHECK_SAVED !== 'undefined') {
  const daily = api('routines', { botId: output.bot.id }).routines.find((r) => r.name === 'Daily check')
  if (daily.folder != null) throw new Error(`Daily check still works in ${daily.folder}`)
  if (daily.timeoutSeconds !== 1800) throw new Error(`Daily check's timeout is ${daily.timeoutSeconds}`)
  const cron = daily.triggers[0]
  if (cron.expression !== '0 9 * * 3' || cron.timeZone !== 'Asia/Tokyo') throw new Error(`Daily check runs ${JSON.stringify(cron)}`)
} else if (typeof CHECK_CREATED !== 'undefined') {
  const made = api('routines', { botId: output.bot.id }).routines.find((r) => r.name === 'Nightly notes')
  if (!made || made.instruction !== 'Write the notes' || made.triggers[0]?.type !== 'cron') throw new Error(`Nightly notes: ${JSON.stringify(made)}`)
} else {
  const name = `Routine check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false }).bot
  api('saveRoutine', {
    botId: bot.id, name: 'Daily check', instruction: 'Report once',
    triggers: [{ type: 'cron', expression: '0 9 * * *', timeZone: 'Europe/Rome' }], timeoutSeconds: 3600, folder: '/tmp',
  })
  api('saveRoutine', { botId: bot.id, name: 'Bot interval', instruction: 'Report once', triggers: [{ type: 'interval', seconds: 600 }], timeoutSeconds: 90 })
  api('saveRoutine', { botId: bot.id, name: 'Webhook check', instruction: 'Report once', triggers: [{ type: 'webhook' }] })
  output.bot = { name, id: bot.id }
}
