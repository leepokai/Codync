// Makes the bot `tasks.yaml` opens and has it add a task to its event box, on the host the phone is paired with
// (HOST_PORT and HOST_TOKEN, passed with `-e`). Its agent is host/tests/fixtures/work_agent.py (TASK_AGENT, its full
// path): a message `ADD <title>|<brief>` adds a task, whose thread works until stopped when its brief says
// `HOLD:<name>` and raises an approval card when it says PERMISSION. `ADD` sends another one and waits until the event
// box has it and the bot's own turn is over (a message sent during it would wait above the composer); `MAX` sets how
// many threads work at once; `SIGN_IN` makes the bot Kimi Code (an agent the host knows by name, so a sign-in gets a
// card) and adds a task of that title whose thread fails once asking to sign in; `ROUTINE` saves a routine of that name
// whose run works until stopped and runs it (a read-only thread); `SAY` sends the bot a message;
// `USAGE` makes the bot Claude Code with Slow down near usage limit on, and posts its status line with that much of the
// five-hour window used (91: near the limit; back to 5 afterwards); `THREAD` starts a thread of the user's with those
// words; `REPLY` makes a group of that name with the bot in it and has the bot's reply there hold (`PAUSE:reply`) until
// the host lists it in the bot's `groupChats`; `CLEANUP`, when the flow completes, stops the bot's work and deletes it
// (and the group).
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

const add = (botId, task) => {
  const title = task.split('|')[0]
  api('send', { botId, text: `ADD ${task}` })
  // An update that changes nothing answers with the bot as the host has it.
  for (let tries = 0; tries < 100; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 10 s
    const bot = api('updateBot', { id: botId }).bot
    if (bot.status === 'idle' && (bot.work || []).some((w) => w.title === title)) return
  }
  throw new Error(`"${title}" never reached the event box`)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.group) api('deleteBot', { botId: output.group.id })
  if (output.bot) {
    api('stopWork', { botId: output.bot.id })
    api('deleteBot', { botId: output.bot.id })
  }
} else if (typeof MAX !== 'undefined') {
  api('updateBot', { id: output.bot.id, maxThreads: Number(MAX) })
} else if (typeof ADD !== 'undefined') {
  add(output.bot.id, ADD)
} else if (typeof SIGN_IN !== 'undefined') {
  api('updateBot', { id: output.bot.id, backend: 'kimi' })
  add(output.bot.id, `${SIGN_IN}|SIGNIN`)
} else if (typeof ROUTINE !== 'undefined') {
  const { routine } = api('saveRoutine', { botId: output.bot.id, name: ROUTINE, instruction: 'HOLD:routine', triggers: [{ type: 'webhook' }] })
  api('runRoutine', { botId: output.bot.id, id: routine.id })
} else if (typeof USAGE !== 'undefined') {
  if (output.bot) api('updateBot', { id: output.bot.id, backend: 'claude', slowNearLimit: true })
  const limits = { five_hour: { used_percentage: Number(USAGE), resets_at: Math.floor(Date.now() / 1000) + 3600 } }
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/ingest/statusline`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ rate_limits: limits }),
  })
  if (res.status !== 204) throw new Error(`statusline: ${res.status} ${res.body}`)
} else if (typeof THREAD !== 'undefined') {
  api('startThread', { botId: output.bot.id, text: THREAD })
} else if (typeof REPLY !== 'undefined') {
  const group = api('createBot', { name: REPLY, kind: 'group', members: [output.bot.id] }).bot
  output.group = { name: REPLY, id: group.id }
  api('send', { botId: group.id, text: 'PAUSE:reply hello' })
  for (let tries = 0; ; tries++) {
    if ((api('updateBot', { id: output.bot.id }).bot.groupChats || []).length) break
    if (tries === 100) throw new Error('the reply never showed in the bot\'s groupChats')
    const until = Date.now() + 100
    while (Date.now() < until) {} // ponytail: the script has no sleep; a busy wait of at most 10 s
  }
} else if (typeof SAY !== 'undefined') {
  api('send', { botId: output.bot.id, text: SAY })
} else {
  const name = `Tasks check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  api('updateBot', { id: bot.id, mode: 'ask', maxThreads: 3 }) // a new bot has no ceiling; the flows count against 3
  output.bot = { name, id: bot.id }
  add(bot.id, 'Audit the repo|HOLD:audit')
}
