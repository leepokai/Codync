// Starts the threads `notification-dots.yaml` looks at, without a bot, on the stand-in Devin of a `--cdp` sandbox
// (HOST_PORT and HOST_TOKEN, passed with `-e`; docs/guides/test-stack.md): one that replies (white), one that fails
// (`[fail]`: red) and one that asks first (`[ask]`: amber). It waits until the host gives each its dot.
// `SEEN=<name>` waits until the host has that thread seen (its white or red dot gone, as an open thread acknowledges);
// `CLEANUP` stops and drops them.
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

const row = (thread) => (api('updateBot', { id: thread.botId }).bot.work || []).find((t) => t.id === thread.taskId) || {}

if (typeof CLEANUP !== 'undefined') {
  for (const thread of Object.values(output.dots || {})) {
    try { api('stopWork', { botId: thread.botId, taskId: thread.taskId }) } catch (e) {}
    try { api('dropWork', { botId: thread.botId, taskId: thread.taskId }) } catch (e) {}
  }
} else if (typeof SEEN !== 'undefined') {
  const thread = output.dots[SEEN]
  until(() => row(thread).dot === undefined, `${SEEN} still has the dot ${row(thread).dot}`)
} else {
  // Each run's own titles, so a phone's list from before can't answer for them.
  const tag = `dots${Math.random().toString(36).slice(2, 6)}`
  output.tag = tag
  const start = (name, marker, dot) => {
    const title = `${tag} ${name}`
    const started = api('startThread', {
      text: `${title} ${marker}`.trim(),
      setup: { backend: 'devin', approval: { permission: 'ask' } },
    })
    return { title, dot, botId: started.botId, taskId: started.taskId }
  }
  output.dots = { reply: start('reply', '', 'unread'), fail: start('fail', '[fail]', 'failed'), ask: start('ask', '[ask]', 'needsYou') }
  for (const [name, thread] of Object.entries(output.dots)) {
    until(() => row(thread).origin === 'user' && row(thread).dot === thread.dot,
      `${name} is ${row(thread).status} with the dot ${row(thread).dot}, not ${thread.dot}`)
  }
}
