// Makes the bot `fallback-edit.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): on Kimi Code, with four fallbacks: Codex on the model "e2e-model", Gemini CLI, Grok Build and Factory Droid.
// `STEP=saved` checks the chain after the edit: Codex back on its default model, still first; `STEP=added`, a fifth step
// (the first available agent not in the chain, top of the + menu) after them. `CLEANUP`, when the flow completes, deletes the bot.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
// A login for `backend` (an API key on a made-up variable), so the agent lists have it on a computer without that agent.
const keyed = (backend) => {
  const { id } = api('addLoginProfile', { backend, kind: 'apiKey' }).loginProfile
  api('setLoginProfileKeys', { loginProfile: id, vars: { MAESTRO_MADE_UP: 'made-up-maestro-value' } })
  return id
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
  for (const id of output.logins || []) try { api('removeLoginProfile', { loginProfile: id }) } catch (e) {}
} else if (typeof STEP !== 'undefined') {
  const expected = STEP === 'added'
    ? new RegExp(`^codex:,gemini:,grok:,droid:,${output.add.id}:$`)
    : /^codex:,gemini:,grok:,droid:$/
  // The details sheet saves a moment after the tap (its autosave waits for edits to settle): read until it lands.
  for (let tries = 0; ; tries++) {
    const chain = api('updateBot', { id: output.bot.id }).bot.fallbacks.map((f) => `${f.backend}:${f.model || ''}`).join(',')
    if (expected.test(chain)) break
    if (tries === 50) throw new Error(`the fallbacks are ${chain}, not ${expected}`)
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 5 s
  }
} else {
  const used = ['kimi', 'codex', 'gemini', 'grok', 'droid']
  const add = api('hello', {}).backends.find((b) => b.available && b.id !== 'custom' && used.indexOf(b.id) === -1)
  if (!add) throw new Error('no available agent outside the chain for + to offer')
  output.logins = [keyed(add.id)]
  const name = `Fallback edit ${Math.random().toString(36).slice(2, 6)}`
  const step = (backend, model = null) => ({ backend, model, modelOptions: {} })
  const bot = api('createBot', {
    name, backend: 'kimi', connectors: [], skills: [], notify: false,
    fallbacks: [step('codex', 'e2e-model'), step('gemini'), step('grok'), step('droid')],
  }).bot
  output.bot = { name, id: bot.id }
  output.add = { id: add.id, name: add.name }
}
