// Makes the bot of `turn-start.yaml` on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`).
// Its agent is host/tests/fixtures/switch_asking_agent.py (SWITCH_AGENT, its full path), which holds up the switch to the
// bot's model that each new conversation starts with: a file in the bot's folder says how, and it is `silent` at first.
// `HOW=asks` has it ask the user instead, `NEW_SESSION` starts a new conversation, `SEND=<text>` then sends that, and
// `CLEANUP`, when the flow completes, deletes the bot again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** The command line of an agent that holds up a switch as `how` says, and no other way. */
const holding = (how) => `sh -c 'rm -f silent asks; touch ${how}; exec python3 -X utf8 -u "${SWITCH_AGENT}"'`

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (output.bot) {
  const { id } = output.bot
  if (typeof HOW !== 'undefined') api('updateBot', { id, command: holding(HOW) })
  if (typeof NEW_SESSION !== 'undefined') api('newSession', { botId: id })
  api('send', { botId: id, text: SEND })
} else {
  const name = `Turn start ${Math.random().toString().slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: holding('silent'), model: 'big', connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
