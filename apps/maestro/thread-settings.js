// Makes the bot `thread-settings.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): on Kimi Code, with Gemini CLI as its fallback; the flow adds the first available agent outside the threads' chain
// under Threads' fallbacks. `STEP=on`
// checks the threads start on the bot's own agent and fallbacks; `STEP=picked`, the threads on Claude Code while the chat stays on Kimi Code; `STEP=added`, one more threads'
// fallback while the chat's chain stays as it was; `STEP=off`, no threads' agent or chain. `CLEANUP`, when the flow completes, deletes the bot.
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
const chain = (steps) => (steps || []).map((f) => f.backend).join(',')

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
  for (const id of output.logins || []) try { api('removeLoginProfile', { loginProfile: id }) } catch (e) {}
} else if (typeof STEP !== 'undefined') {
  const expected = {
    on: /^threads on kimi \[gemini\], chat \[gemini\]$/,
    picked: /^threads on claude \[gemini\], chat \[gemini\]$/,
    added: new RegExp(`^threads on claude \\[gemini,${output.add.id}\\], chat \\[gemini\\]$`),
    off: /^threads on none \[\], chat \[gemini\]$/,
  }[STEP]
  // The details sheet saves a moment after the tap (its autosave waits for edits to settle): read until it lands.
  let seen, steps
  for (let tries = 0; ; tries++) {
    const bot = api('updateBot', { id: output.bot.id }).bot
    seen = `threads on ${bot.threadAgent ? bot.threadAgent.backend : 'none'} [${chain(bot.threadFallbacks)}], chat [${chain(bot.fallbacks)}]`
    steps = (bot.threadFallbacks || []).length
    if (expected.test(seen) && (STEP !== 'added' || steps === output.threadSteps + 1)) break
    if (tries === 50) throw new Error(`${seen}, not ${expected}${STEP === 'added' ? ` with one step more than ${output.threadSteps}` : ''}`)
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 5 s
  }
  output.threadSteps = steps
} else {
  const used = ['claude', 'gemini']
  const add = api('hello', {}).backends.find((b) => b.available && b.id !== 'custom' && used.indexOf(b.id) === -1)
  if (!add) throw new Error('no available agent outside the threads chain for + to offer')
  output.logins = ['claude', add.id].map(keyed)
  const name = `Threads check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'kimi', connectors: [], skills: [], notify: false,
    fallbacks: [{ backend: 'gemini', model: null, modelOptions: {} }],
  }).bot
  output.bot = { name, id: bot.id }
  output.add = { id: add.id, name: add.name }
}
