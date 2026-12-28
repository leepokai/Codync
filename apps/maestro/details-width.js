// Sets up `details-width.yaml` on a `--cdp` sandbox (HOST_PORT and HOST_TOKEN, passed with `-e`;
// docs/guides/test-stack.md): a bot whose dev server listens on nine ports, a row wider than the card would be if its
// ports never gave way. The tool's call comes through the host's API, so no agent or model runs. `CLEANUP`, when the
// flow completes, deletes the bot (its server goes with it).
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
} else {
  const tag = Math.random().toString(36).slice(2, 6)
  const name = `Details width ${tag}`
  const bot = api('createBot', {
    name, backend: 'custom', command: 'unused', connectors: [], skills: [], mode: 'approveAll', notify: false,
  }).bot
  // Below where the system hands out ports, so none is taken for one of its own.
  const first = 20000 + Math.floor(Math.random() * 10000)
  // sleep-ok: the fixture process holds its ports until the host kills it.
  const listen = `import socket,time\nheld=[]\nfor p in range(${first},${first + 9}):\n s=socket.socket();s.bind(('127.0.0.1',p));s.listen();held.append(s)\ntime.sleep(3600)`
  api('chatCall', { botId: bot.id, name: 'start_dev_server', arguments: { name: `many${tag}`, command: `python3 -c "${listen}"` } })
  output.bot = { name, id: bot.id }
  output.server = `many${tag}`
  output.port = String(first)
}
