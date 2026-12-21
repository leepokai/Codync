// Makes the bot `fallback-reorder.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): on Kimi Code, with Gemini CLI, Grok Build, Factory Droid, Codex and Qwen Code as its fallbacks. `ORDER` checks the chain's agents
// in that order (comma-separated), reading until the details sheet's autosave lands (5 s at most); `CLEANUP`, when the flow completes, deletes the bot.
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
} else if (typeof ORDER !== 'undefined') {
  for (let tries = 0; ; tries++) {
    const chain = api('updateBot', { id: output.bot.id }).bot.fallbacks.map((f) => f.backend).join(',')
    if (chain === ORDER) break
    if (tries === 50) throw new Error(`the fallbacks are ${chain}, not ${ORDER}`)
    const until = Date.now() + 100
    while (Date.now() < until) {} // the script has no sleep; a busy wait of at most 5 s
  }
} else {
  const name = `Fallback order ${Math.random().toString(36).slice(2, 6)}`
  const step = (backend) => ({ backend, model: null, modelOptions: {} })
  const bot = api('createBot', {
    name, backend: 'kimi', connectors: [], skills: [], notify: false, fallbacks: ['gemini', 'grok', 'droid', 'codex', 'qwen'].map(step),
  }).bot
  output.bot = { name, id: bot.id }
}
