// Makes the bot `changed-keys.yaml` changes the key of, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`): on an API key login profile of the stand-in Devin's (host/tests/fixtures/bin/devin), which answers
// with the key it was started with. Its first message starts it on the key `old`. Without that stand-in the flow sits
// out. `CLEANUP`, when the flow completes, deletes the bot and the login profile.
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
    api('deleteBot', { botId: output.bot.id })
    api('removeLoginProfile', { loginProfile: output.bot.profile })
  }
} else {
  const devin = api('hello', {}).backends.find((b) => b.id === 'devin')
  if (devin && /fixtures\/bin\/devin$/.test(devin.path || '')) {
    const tag = Math.random().toString(36).slice(2, 6)
    const [name, login] = [`Changed key ${tag}`, `Key ${tag}`]
    const profile = api('addLoginProfile', { backend: 'devin', kind: 'apiKey' }).loginProfile.id
    api('renameLoginProfile', { backend: 'devin', loginProfile: profile, name: login })
    api('setLoginProfileKeys', { loginProfile: profile, vars: { STAND_IN_KEY: 'old' } })
    const { bot } = api('createBot', { name, backend: 'devin', loginProfile: profile, connectors: [], skills: [], notify: false })
    output.bot = { name, login, profile, id: bot.id }
    api('send', { botId: bot.id, text: 'Which key?' })
  } else {
    output.bot = null
  }
}
