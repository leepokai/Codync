// Makes the bot `fallback-same-login.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`): on Kimi Code's model "big", with the same login on the model "small" as its fallback (one account, two
// models). `STEP=saved` checks the chain after the edit: still the same login, now on the agent's default model. `CLEANUP`,
// when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const chain = (bot) => bot.fallbacks.map((f) => `${f.backend}:${f.loginProfile || ''}:${f.model || ''}`).join(',')

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STEP !== 'undefined') {
  const now = chain(api('updateBot', { id: output.bot.id }).bot)
  if (now !== 'kimi::') throw new Error(`the fallbacks are ${now}, not kimi::`)
} else {
  const name = `Fallback same login ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'kimi', model: 'big', connectors: [], skills: [], notify: false,
    fallbacks: [{ backend: 'kimi', model: 'small', modelOptions: {} }],
  }).bot
  // The host keeps the bot's own login as a fallback on another model.
  if (chain(bot) !== 'kimi::small') throw new Error(`the host kept ${chain(bot)}, not kimi::small`)
  output.bot = { name, id: bot.id }
}
