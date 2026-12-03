// Makes the bot `project-settings.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`), with PROJECT_DIR (the folder project-settings.yaml's header makes) as its default project, so its chat
// gets the project settings offer. Its agent is host/tests/fixtures/instructions_agent.py (FIXTURE_AGENT). `STATE` checks the bot's
// answer on the host (`ask`, `on` or `off`); `CLEANUP`, when the flow completes, deletes the bot again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** Waits until `check()` holds, for at most 10 s. */
const until = (check, what) => {
  for (let tries = 0; tries < 50; tries++) {
    if (check()) return
    const end = Date.now() + 200
    while (Date.now() < end) {} // the script has no sleep; a busy wait of at most 10 s
  }
  throw new Error(what)
}

// An update that changes nothing answers with the bot as the host has it.
const state = (id) => (api('updateBot', { id }).bot.projectSettings || {}).state

if (typeof STATE !== 'undefined') {
  until(() => state(output.bot.id) === STATE, `the project settings are "${state(output.bot.id)}", not "${STATE}"`)
} else if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else {
  const name = `Project settings check ${Math.random().toString(36).slice(2, 6)}`
  const id = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${FIXTURE_AGENT}'`, projects: [PROJECT_DIR], connectors: [], skills: [], notify: false,
    // A Codex fallback reads the project's .codex/config.toml, which Codex doesn't trust yet: a group with a problem.
    fallbacks: [{ backend: 'codex', model: null, modelOptions: {} }],
  }).bot.id
  until(() => state(id) === 'ask', `${name} was never asked about its project's agent settings`)
  output.bot = { name, id }
}
