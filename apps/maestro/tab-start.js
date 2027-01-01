// Fills the two lists `tab-start.yaml` scrolls, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed
// with `-e`): 18 bots, and 24 threads of one more, whose agent can't start, so each ends at once and the rows then stand
// still. Both lists have the newest on top: `first` is made last. `CLEANUP`, when the flow completes, deletes the bots.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof CLEANUP !== 'undefined') {
  for (const botId of output.made || []) api('deleteBot', { botId })
} else {
  const tag = String(Math.random()).slice(2, 6)
  const made = []
  // Kept after each: a run that fails half way deletes what it made.
  const make = (name) => {
    made.push(api('createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false }).bot.id)
    output.made = made
    return name
  }
  const fill = (count, add) => {
    const names = Array.from({ length: count }, (_, i) => add(`${tag}-${String(i + 1).padStart(2, '0')}`))
    return { first: names[count - 1], last: names[0] }
  }
  make(`Threads of ${tag}`)
  const [botId] = made
  output.threads = fill(24, (number) => {
    const text = `Thread ${number}`
    api('startThread', { botId, text })
    return text
  })
  output.bots = fill(18, (number) => make(`Bot ${number}`))
}
