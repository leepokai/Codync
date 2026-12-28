// Makes the bot and thread `agent-browse.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN,
// passed with `-e`): both on Codex played by host/tests/fixtures/work_agent.py (TASK_AGENT, its full path), beside the
// sandbox's stand-in Devin with a second login (an API key one, on a made-up variable). On a computer that runs no
// stand-in Devin the flow sits out. `STEP=stays` checks, over a second after the look (the phones save 0.6 s after a
// change), that WHERE (`chat` or `thread`) is still on WANT (`codex`, `default` or `side`: Devin's logins);
// `STEP=moved` waits for it to be there. `CLEANUP`, when the flow completes, deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const pause = (ms) => {
  const stop = Date.now() + ms
  while (Date.now() < stop) {} // ponytail: the script has no sleep; a busy wait, 10 s in all at most
}
const made = output.browse
const bot = () => api('updateBot', { id: made.id }).bot
const thread = () => (bot().work || []).find((t) => t.id === made.taskId)
const place = (backend, login) => (backend === 'devin' ? (login === made.side ? 'side' : login ? login : 'default') : backend)
const now = () => {
  if (WHERE === 'chat') return place(bot().backend, bot().loginProfile)
  return place(thread().runsOn, thread().loginProfile)
}

if (typeof CLEANUP !== 'undefined') {
  if (made) {
    api('deleteBot', { botId: made.id })
    api('removeLoginProfile', { loginProfile: made.side })
  }
} else if (typeof STEP !== 'undefined') {
  if (STEP === 'stays') pause(1500)
  for (let tries = 0; now() !== WANT; tries++) {
    if (STEP === 'stays' || tries === 16) throw new Error(`the ${WHERE} is on ${now()}, not ${WANT}`)
    pause(500)
  }
} else {
  const devin = api('hello', {}).backends.find((b) => b.id === 'devin')
  if (devin && /fixtures\/bin\/devin$/.test(devin.path || '')) {
    const tag = Math.random().toString(36).slice(2, 6)
    const name = `Browse check ${tag}`
    const sideName = `Side ${tag}`
    const side = api('addLoginProfile', { backend: 'devin', kind: 'apiKey' }).loginProfile.id
    api('setLoginProfileKeys', { loginProfile: side, vars: { MAESTRO_MADE_UP: 'made-up-maestro-value' } })
    api('renameLoginProfile', { backend: 'devin', loginProfile: side, name: sideName })
    const { id } = api('createBot', {
      name, backend: 'codex', command: `python3 -X utf8 -u '${TASK_AGENT}'`, connectors: [], skills: [], notify: false,
    }).bot
    const title = `Look around ${tag}`
    const { taskId } = api('startThread', { botId: id, text: title })
    output.bot = { name }
    output.browse = { name, id, side, sideName, title, taskId, agent: devin.name }
  } else {
    output.browse = null
  }
}
