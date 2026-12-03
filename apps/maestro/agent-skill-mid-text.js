// Makes the skill and the bot `agent-skill-mid-text.yaml` opens, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`): a Codync skill on, and an agent played by host/tests/fixtures/commands_agent.py
// (FIXTURE_AGENT, its full path) started with `skills`, which lists its own skill `tidy` beside its commands `review`
// and `compact`. The list arrives with the bot's first session, so one message goes first. `VERIFY`: the message the
// host keeps is exactly `fix /tidy now`. `CLEANUP`, when the flow completes, deletes both again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
// Waits up to 30 s for `done` to return something.
const until = (what, done) => {
  for (let tries = 0; tries < 60; tries++) {
    const got = done()
    if (got) return got
    const stop = Date.now() + 500
    while (Date.now() < stop) {} // ponytail: the script has no sleep; a busy wait of at most 30 s
  }
  throw new Error(what)
}
const userTexts = () => api('history', { botId: output.bot.id }).entries.filter((e) => e.kind === 'user').map((e) => e.data.text)

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
  if (output.skill) api('removeSkill', { id: output.skill.id })
} else if (typeof VERIFY !== 'undefined') {
  const want = 'fix /tidy now'
  const sent = until('the message never reached the host', () => { const t = userTexts(); return t[t.length - 1] === want && t })
  if (sent[sent.length - 1] !== want) throw new Error(`sent ${JSON.stringify(sent)}, not ${JSON.stringify(want)}`)
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const skill = api('installSkill', { name: `Agent Mid ${run}`, description: 'Checks the agent skill list', instructions: 'Say hi.' }).skill
  output.skill = { name: skill.name, id: skill.id }
  const name = `Agent skill check ${run}`
  const command = `python3 -X utf8 -u '${FIXTURE_AGENT}' skills`
  const bot = api('createBot', { name, backend: 'custom', command, connectors: [], skills: [skill.id], notify: false }).bot
  output.bot = { name, id: bot.id }
  api('send', { botId: bot.id, text: 'hi', clientNonce: `agent-skill-${bot.id}-1` })
  until('the agent never listed its skill', () => (api('updateBot', { id: bot.id }).bot.agentCommands || [])
    .some((c) => c.name === 'tidy' && c.skill))
}
