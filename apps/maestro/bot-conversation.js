// Makes the two bots `bot-conversation.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`), both on host/tests/fixtures/team_agent.py (TEAM_AGENT, its full path): the sender asks the receiver
// with send_message (`DELEGATE <id> ANSWER <words>`), and the receiver answers with send_message(replyTo), which comes
// back to the sender's chat as "Relayed: <words>", and concludes for its own chat about "Release". `CLEANUP`, when the
// flow completes, deletes the bots and their conversation.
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
  const make = (name) => api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TEAM_AGENT}' --report --topic=Release`, connectors: [], skills: [], notify: false,
  }).bot
  const sender = make(`Asker ${run}`)
  const receiver = make(`Answerer ${run}`)
  output.made = [sender.id, receiver.id]
  output.sender = sender.name
  output.bot = sender // subflows/bot-list.yaml waits for it
  output.receiver = receiver.name
  output.answer = `looks good ${run}`
  api('send', { botId: sender.id, text: `DELEGATE ${receiver.id} ANSWER ${output.answer}` })
}
