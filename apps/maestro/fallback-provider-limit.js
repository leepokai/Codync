// Makes the bot `fallback-provider-limit.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`): on OpenCode, played by host/tests/fixtures/relay_agent.py (FIXTURE_AGENT, its full path), which
// answers the way OpenCode 2 does when its model's provider is out of quota, with a second OpenCode as used up as it
// and then Codex (the same script) as its fallbacks; one message puts it on Codex. `CLEANUP`, when the flow completes,
// deletes the bot again.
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
} else {
  const tag = Math.random().toString(36).slice(2, 8)
  const name = `Limit check ${tag}`
  // Models of this run's own: the last run's used-up one may still rest.
  const model = `gateway/glm-${tag}`
  const agent = (as) => `python3 -X utf8 -u '${FIXTURE_AGENT}' ${as}`
  // Printed into the bot's workspace, where the agent runs, in a shell of its own (the host execs the command).
  const quota = '{\\"code\\": -32003, \\"message\\": \\"Please check your plan\\", \\"data\\": {\\"service\\": \\"session\\", \\"errorName\\": \\"provider.quota\\", \\"status\\": 429}}'
  const usedUp = (as) => `sh -c "echo '${quota}' > ${as}.error.json && exec ${agent(as)}"`
  const bot = api('createBot', {
    name, backend: 'opencode', model, connectors: [], skills: [], notify: false, command: usedUp('primary'),
    fallbacks: [
      { backend: 'opencode', command: usedUp('second'), model, modelOptions: {} },
      { backend: 'codex', command: agent('standin'), model: null, modelOptions: {} },
    ],
  }).bot
  output.bot = { name, id: bot.id, model }
  api('send', { botId: bot.id, text: 'Hello', clientNonce: `limit-${bot.id}` })
  let kept
  for (let tries = 0; tries < 60 && !(kept && kept.agentStep && kept.agentStep.agent === 'codex'); tries++) {
    const until = Date.now() + 500
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 30 s
    kept = api('updateBot', { id: bot.id }).bot
  }
  if (!(kept.agentStep && kept.agentStep.agent === 'codex')) throw new Error('the bot never moved to its last fallback')
  const rests = kept.resting.filter((r) => r.model === model).map((r) => r.reason)
  if (rests.join() !== 'usageLimit,usageLimit') throw new Error(`the used-up models rest as ${rests.join()}`)
}
