// Makes the bot and the skill `right-to-left.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`), with a reply in Arabic whose last blocks are English and code. Its agent is
// host/tests/fixtures/mode_agent.py (MODE_AGENT, its full path). `SENT`: the user's own messages, in Arabic with the
// skill in the middle, alone, and in English. `VERIFY`: the last message the host keeps is the Arabic one as typed.
// `CLEANUP`, when the flow completes, deletes both again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
// The script has no sleep: a busy wait of at most 30 s.
const until = (done, what) => {
  for (let tries = 0; !done(); tries++) {
    if (tries === 60) throw new Error(what)
    const next = Date.now() + 500
    while (Date.now() < next) {}
  }
}
const entries = () => api('history', { botId: output.bot.id, limit: 20 }).entries
const answered = (text) => entries().some((e) => e.data.final && e.data.text.endsWith(text))

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
  if (output.skill) api('removeSkill', { id: output.skill.id })
} else if (typeof SENT !== 'undefined') {
  for (const text of [`Use /${output.skill.id} now`, 'مرحبا', `استخدم /${output.skill.id} الآن`]) {
    api('send', { botId: output.bot.id, text })
    until(() => answered(text), `no answer to ${text}`)
  }
} else {
  const run = Math.random().toString(36).slice(2, 6)
  const skill = api('installSkill', { name: `Chip Skill ${run}`, description: 'Checks the chip', instructions: 'Say hi.' }).skill
  output.skill = { id: skill.id, name: `Chip Skill ${run}` }
  const name = `Direction ${run}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${MODE_AGENT}' --brief`, connectors: [], skills: [skill.id], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
  // A bot writes in its chat once it has a session.
  api('send', { botId: bot.id, text: 'hello' })
  until(() => answered('hello'), 'the bot never answered')
  const text = [
    'مرحبا بك في Codync، هذه رسالة طويلة بما يكفي لتنزل إلى سطر آخر', '- عنصر في القائمة\n  - عنصر أعمق', '> اقتباس قصير',
    '| اسم | حجم |\n|---|---|\n| ملف | 12 |', 'In English', '```\nnpm test\n```',
  ].join('\n\n')
  api('chatCall', { botId: bot.id, name: 'send_message', arguments: { to: 'user', text } })
}
