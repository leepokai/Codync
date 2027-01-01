// A probe, not for the repository: the bot `zz-walk-2-sent.yaml` starts threads with, on the host the phone is paired with (HOST_PORT
// and HOST_TOKEN), run by host/tests/fixtures/work_agent.py (TASK_AGENT). `STEP=first` waits for the first thread to run on the bot's own
// default; `move` gives the bot another model; `second` waits for the next thread to run on that; `busy` has one thread work until it is
// stopped and the bot slow down near its usage limit, which it then is, so the next one waits; `CLEANUP` takes both back.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const until = (check, what) => {
  for (let tries = 0; tries < 60; tries++) {
    if (check()) return
    const stop = Date.now() + 500
    while (Date.now() < stop) {}
  }
  throw new Error(what())
}
const bot = () => api('updateBot', { id: output.bot.id }).bot
const task = (title) => (bot().work || []).find((t) => t.title.startsWith(title))

const usage = (used) => {
  const limits = { five_hour: { used_percentage: used, resets_at: Math.floor(Date.now() / 1000) + 3600 } }
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/ingest/statusline`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ rate_limits: limits }),
  })
  if (res.status !== 204) throw new Error(`statusline: ${res.status} ${res.body}`)
}

if (typeof CLEANUP !== 'undefined') {
  usage(5)
  if (output.bot) {
    api('stopWork', { botId: output.bot.id })
    api('deleteBot', { botId: output.bot.id })
  }
} else if (typeof STEP === 'undefined') {
  const tag = String(Math.random()).slice(2, 6)
  const name = `Pip ${tag}`
  const made = api('createBot', { name, backend: 'claude', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false }).bot
  output.bot = {
    name, id: made.id, tag, first: `Thread place one ${tag}`, second: `Thread place two ${tag}`, third: `Thread place three ${tag}`,
    fourth: `Thread place four ${tag}`, other: `Thread place other ${tag}`,
  }
  console.log(`made ${name}, model ${made.model}`)
} else if (STEP === 'first') {
  until(() => task(output.bot.first), () => 'no first thread')
  const model = task(output.bot.first).model
  console.log(`the first thread's model: ${JSON.stringify(model)}`)
  if (model && model.id) throw new Error(`the first thread runs on ${model.id}, not its bot's own`)
} else if (STEP === 'move') {
  api('updateBot', { id: output.bot.id, model: 'e2e-bots' })
  until(() => bot().model === 'e2e-bots', () => `the bot is on ${bot().model}`)
} else if (STEP === 'second') {
  until(() => task(output.bot.second), () => 'no second thread')
  const model = task(output.bot.second).model
  console.log(`the second thread's model: ${JSON.stringify(model)}, its bot's ${bot().model}`)
  if (!model || model.id !== 'e2e-bots') throw new Error(`the second thread runs on ${JSON.stringify(model)}, not on what its bot has now`)
} else if (STEP === 'busy') {
  api('updateBot', { id: output.bot.id, slowNearLimit: true })
  api('startThread', { botId: output.bot.id, text: `HOLD:${output.bot.tag} keep working` })
  until(() => (bot().work || []).some((t) => t.status === 'working' || t.status === 'running'), () => JSON.stringify((bot().work || []).map((t) => t.status)))
  usage(91)
  console.log(JSON.stringify(bot().work.map((t) => [t.title, t.status])))
} else if (STEP === 'kept') {
  until(() => task(output.bot.second), () => 'the thread sent without choosing went to no bot of this flow')
  console.log(`sent without choosing, with its bot: ${JSON.stringify(task(output.bot.second).title)}`)
} else if (STEP === 'free') {
  usage(5)
  api('updateBot', { id: output.bot.id, slowNearLimit: false })
  api('stopWork', { botId: output.bot.id })
} else if (STEP === 'waited') {
  const waited = () => (bot().work || []).find((t) => t.title.includes(output.bot.other))
  until(waited, () => `no thread with the words that waited: ${JSON.stringify((bot().work || []).map((t) => t.title))}`)
  console.log(`the words that waited went next: ${JSON.stringify(waited().title)}`)
}
