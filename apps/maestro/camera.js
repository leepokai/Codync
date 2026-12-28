// Makes the chat `composer-camera.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`; its agent is host/tests/fixtures/file_agent.py, FILE_AGENT). `CHECK` waits for the photo the flow sent: one
// user message whose only attachment is a `camera-<seconds>.jpg` of some size. `CLEANUP` deletes the bot again.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  if (output.bot) api('deleteBot', { botId: output.bot.id })
} else if (typeof CHECK !== 'undefined') {
  let photo = null
  for (let tries = 0; tries < 300 && !photo; tries++) {
    const until = Date.now() + 100
    while (Date.now() < until) {} // the script has no sleep; a busy wait of at most 30 s
    photo = api('history', { botId: output.bot.id, limit: 10 }).entries
      .flatMap((e) => e.data.attachments || [])
      .find((a) => /^camera-\d+\.jpg$/.test(a.name) && a.size > 0)
  }
  if (!photo) throw new Error('no camera-<seconds>.jpg reached the bot')
} else {
  const name = `Camera check ${Math.random().toString(36).slice(2, 6)}`
  const bot = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${FILE_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  output.bot = { name, id: bot.id }
}
