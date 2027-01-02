// Sets the host's "Move active bots to the top" switch straight through its API (HOST_PORT and HOST_TOKEN, passed with
// `-e`), the way another device does, for `auto-order.yaml`. `ENABLED` is the state to set; the first call keeps the
// state the host had in `output.wasAutoOrder`, and `RESTORE` puts it back when the flow completes.
// `ROWS` makes the three bots of `output.rows`, each put on top by a message, the third one first. Their agent is
// host/tests/fixtures/mode_agent.py (ECHO_AGENT, its full path), which repeats what it's told. `SAY` sends one of them a
// message; `RENAME` puts "Renamed" before one's name; `ORDER` waits until the host has them in that order; `RESTORE`
// deletes them.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

/** Waits until `check()` holds, for at most 90 s. */
const until = (check, what) => {
  for (let tries = 0; tries < 450; tries++) {
    if (check()) return
    const end = Date.now() + 200
    while (Date.now() < end) {} // ponytail: the script has no sleep; a busy wait of at most 90 s
  }
  throw new Error(what)
}
const bot = (row) => api('updateBot', { id: output.rows[row].id }).bot
const say = (row, text) => {
  api('send', { botId: output.rows[row].id, text })
  until(() => { const { lastMine, lastMessage } = bot(row); return !lastMine && lastMessage.includes(text) }, `${row} didn't answer ${text}`)
}

if (typeof ROWS !== 'undefined') {
  const run = Math.random().toString(36).slice(2, 6)
  output.rows = {}
  for (const row of ['Third', 'Second', 'First']) {
    const name = `${row} ${run}`
    const made = api('createBot', {
      name, backend: 'custom', command: `python3 -X utf8 -u '${ECHO_AGENT}' --brief`, connectors: [], skills: [], notify: false,
    }).bot
    output.rows[row.toLowerCase()] = { name, id: made.id }
    say(row.toLowerCase(), 'hello')
    // Read, so that the dot a row gets later is that message's.
    api('markRead', { botId: made.id })
  }
} else if (typeof SAY !== 'undefined') {
  say(SAY, 'news')
} else if (typeof RENAME !== 'undefined') {
  const row = output.rows[RENAME]
  row.name = `Renamed ${row.name}`
  api('updateBot', { id: row.id, name: row.name })
} else if (typeof ORDER !== 'undefined') {
  const places = () => ORDER.split(',').map((row) => bot(row).position)
  until(() => places().every((place, i, all) => i === 0 || all[i - 1] < place), `the host has ${ORDER} at ${places()}`)
} else {
  if (output.wasAutoOrder === undefined) output.wasAutoOrder = api('hello', {}).autoOrder === true
  const enabled = typeof RESTORE !== 'undefined' ? output.wasAutoOrder : ENABLED === 'true'
  api('setAutoOrder', { enabled })
  if (typeof RESTORE !== 'undefined') for (const { id } of Object.values(output.rows || {})) api('deleteBot', { botId: id })
}
