// Makes the group `group-answers.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): three members on host/tests/fixtures/team_agent.py (TEAM_AGENT, its full path), each with one answer to whatever
// it's asked. The first in the list has nothing to add, the second takes a while. `TAG` writes the user's message that
// tags the second and the third. `CLEANUP`, when the flow completes, deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const id of output.made || []) api('deleteBot', { botId: id })
} else if (typeof TAG !== 'undefined') {
  api('send', { botId: output.group.id, text: `@${output.second} @${output.third} Sure?` })
} else {
  // Each phone's shard makes its own group on the one host.
  const run = Math.random().toString(36).slice(2, 6)
  const member = (name, says, takes) => api('createBot', {
    name: `${name}${run}`, backend: 'custom', connectors: [], skills: [], notify: false,
    command: `python3 -X utf8 -u '${TEAM_AGENT}' '--says=${says}' --takes=${takes}`,
  }).bot
  const members = [member('Quiet', '(pass)', 0), member('Early', 'Friday works for me.', 8), member('Last', 'Go with Friday.', 0)]
  output.group = api('createBot', { name: `Crew ${run}`, kind: 'group', members: members.map((bot) => bot.id) }).bot
  output.made = [output.group.id, ...members.map((bot) => bot.id)]
  output.bot = output.group // subflows/bot-list.yaml waits for it
  output.second = members[1].name
  output.third = members[2].name
}
