// Makes the bot `model-providers.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): on an API key login profile of the sandbox's stand-in Devin whose variable has it list models of two providers
// (host/tests/fixtures/bin/README.md). On a computer that runs no stand-in Devin the flow sits out. `STEP=saved` waits for
// the bot to be on MODEL; `CLEANUP`, when the flow completes, deletes both.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.providers) {
    api('deleteBot', { botId: output.providers.id })
    api('removeLoginProfile', { loginProfile: output.providers.profile })
  }
} else if (typeof STEP !== 'undefined') {
  for (let tries = 0; ; tries++) {
    const model = api('updateBot', { id: output.providers.id }).bot.model || null
    if (model === MODEL) break
    if (tries === 20) throw new Error(`the bot is still on ${model}`)
    const stop = Date.now() + 500
    while (Date.now() < stop) {} // ponytail: the script has no sleep; a busy wait of at most 10 s
  }
} else {
  const devin = api('hello', {}).backends.find((b) => b.id === 'devin')
  if (devin && /fixtures\/bin\/devin$/.test(devin.path || '')) {
    const name = `Providers check ${Math.random().toString(36).slice(2, 6)}`
    const profile = api('addLoginProfile', { backend: 'devin', kind: 'apiKey' }).loginProfile.id
    api('setLoginProfileKeys', { loginProfile: profile, vars: { STAND_IN_PROVIDERS: '1' } })
    const bot = api('createBot', { name, backend: 'devin', loginProfile: profile, connectors: [], skills: [], notify: false }).bot
    output.providers = { name, id: bot.id, profile }
  } else {
    output.providers = null
  }
}
