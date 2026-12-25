// Makes the bot `thread-folder-model.yaml` starts a thread with, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`): a bot whose one project is the home folder, so its own folder is a second choice.
// It is a Claude Code bot on a scripted agent (host/tests/fixtures/work_agent.py as TASK_AGENT, its full path), which
// takes any model. `STEP=started` waits for the thread the phone started to work in the bot's own folder on the model
// typed (`MODEL`); `STEP=switched` for that thread to be on `MODEL` while its bot keeps its own; `CLEANUP` deletes the
// bot with its threads.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** Waits until `check()` holds, for at most 20 s. */
const until = (check, what) => {
  for (let tries = 0; tries < 40; tries++) {
    if (check()) return
    const stop = Date.now() + 500
    while (Date.now() < stop) {} // ponytail: the script has no sleep; a busy wait of at most 20 s
  }
  throw new Error(what())
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof STEP !== 'undefined') {
  const bot = () => api('updateBot', { id: output.bot.id }).bot
  const task = () => (bot().work || []).find((t) => t.title.startsWith(output.bot.message))
  const model = () => task()?.model?.id ?? null
  if (STEP === 'started') {
    until(() => task()?.folder === output.bot.cwd && model() === MODEL, () => `the thread works in ${task()?.folder} on ${model()}`)
  } else {
    until(() => model() === MODEL, () => `the thread is still on ${model()}`)
    until(() => task().status === 'done', () => `the thread is ${task().status}, not done`)
    if (bot().model !== output.bot.model) throw new Error(`its bot moved to ${bot().model}`)
  }
} else {
  const tag = Math.random().toString(36).slice(2, 6)
  const name = `Folder check ${tag}`
  const home = api('hello', {}).home
  const bot = api('createBot', { name, backend: 'claude', command: `python3 -X utf8 -u '${TASK_AGENT}'`, projects: [home], connectors: [], skills: [], notify: false }).bot
  output.bot = { name, id: bot.id, cwd: bot.cwd, model: bot.model ?? null, message: `Thread folder ${tag}` }
}
