// Makes the bot `bot-sandbox.yaml` opens, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`). Its agent is host/tests/fixtures/sandbox_agent.py (SANDBOX_AGENT, its full path), which writes where it is told
// without asking. `WANT_HOLD`, `WANT_NETWORK` and `WANT_APPS` check the Sandbox settings the host keeps; `CLEANUP`, when the flow
// completes, deletes the bot again. `ASK` (sandbox-network-card.yaml) puts the bot on an allowlist and has it try that domain.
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
} else if (typeof ASK !== 'undefined') {
  api('setBotSandbox', { botId: output.bot.id, change: { hold: 'codync', network: 'allowlist' } })
  api('send', { botId: output.bot.id, text: `DO:proxy:${ASK}`, clientNonce: `${Date.now()}` })
} else if (typeof WANT_HOLD !== 'undefined' || typeof WANT_NETWORK !== 'undefined' || typeof WANT_APPS !== 'undefined') {
  const [field, wanted] = typeof WANT_HOLD !== 'undefined' ? ['hold', WANT_HOLD]
    : typeof WANT_NETWORK !== 'undefined' ? ['network', WANT_NETWORK] : ['isolateApps', WANT_APPS]
  let kept
  for (let tries = 0; tries < 20 && String(kept) !== wanted; tries++) {
    const until = Date.now() + 200
    while (Date.now() < until) {} // the script has no sleep; a busy wait of at most 4 s
    kept = api('botSandbox', { botId: output.bot.id }).bot.sandbox[field]
  }
  if (String(kept) !== wanted) throw new Error(`the host keeps ${field} ${kept}, not ${wanted}`)
} else {
  const name = `Sandbox check ${Math.random().toString(36).slice(2, 6)}`
  const { id, sandbox } = api('createBot', {
    name, backend: 'custom', command: `python3 -X utf8 -u '${SANDBOX_AGENT}'`, connectors: [], skills: [], notify: false,
  }).bot
  // A CI runner without a sandbox: the choice is shown off, with the reason.
  output.bot = { name, id, held: !sandbox.unavailable, network: !sandbox.networkUnavailable }
}
