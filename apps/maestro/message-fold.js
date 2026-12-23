// Makes the two bots `message-fold.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`): the sender on host/tests/fixtures/team_agent.py (TEAM_AGENT) asks the receiver on long_reply_agent.py
// (LONG_AGENT) with send_message (`DELEGATE <id> ANSWER <words>`), and the receiver's twelve-paragraph answer folds.
// `CLEANUP`, when the flow completes, deletes the bots and their conversation.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  const made = output.made || []
  if (made.length) {
    const entries = api('history', { botId: made[0], limit: 50 }).entries
    const link = entries.find((e) => e.data.conversation)
    if (link) api('deleteBot', { botId: link.data.conversation.id })
  }
  for (const id of made) api('deleteBot', { botId: id })
} else {
  // Each phone's shard makes its own pair on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const make = (name, agent) => api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${agent}' --report`, connectors: [], skills: [], notify: false,
  }).bot
  const sender = make(`Asker ${run}`, TEAM_AGENT)
  const receiver = make(`Long ${run}`, LONG_AGENT)
  output.made = [sender.id, receiver.id]
  output.sender = sender.name
  output.bot = sender // subflows/bot-list.yaml waits for it
  output.receiver = receiver.name
  output.answer = `looks good ${run}`
  api('send', { botId: sender.id, text: `DELEGATE ${receiver.id} ANSWER ${output.answer}` })
}
