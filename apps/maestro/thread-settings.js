// Makes the bot `thread-settings.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): on Kimi Code, with Gemini CLI as its fallback: an agent the + under Threads' fallbacks never picks (it takes an
// installed one), so its new step is one the host keeps even with only Claude Code and Codex signed in here. `STEP=on`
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
const chain = (steps) => (steps || []).map((f) => f.backend).join(',')

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STEP !== 'undefined') {
  const expected = {
    on: /^threads on kimi \[gemini\], chat \[gemini\]$/,
    picked: /^threads on claude \[gemini\], chat \[gemini\]$/,
    added: /^threads on claude \[gemini,[^\]]+\], chat \[gemini\]$/,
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
  const name = `Threads check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'kimi', connectors: [], skills: [], notify: false,
    fallbacks: [{ backend: 'gemini', model: null, modelOptions: {} }],
  }).bot
  output.bot = { name, id: bot.id }
}
