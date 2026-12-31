// What happens on the other computer while `groups-across.yaml` runs: groups-across-setup.mjs (LAPTOP, its address) does
// what `DO` names there. `/allow` asks again until the card has come (up to a minute). `output.bot` is the bot or group
// subflows/bot-list.yaml waits for.
const ask = () => {
  const res = http.post(`${LAPTOP}${DO}`, { body: '{}' })
  if (res.status !== 200) throw new Error(`${DO}: ${res.status} ${res.body}`)
  return json(res.body)
}

if (typeof DO === 'undefined') {
  output.bot = { name: ADA }
} else {
  let answer = ask()
  const end = Date.now() + 60000
  while (DO === '/allow' && !answer.ready && Date.now() < end) answer = ask()
  if (DO === '/allow' && !answer.ready) throw new Error('No Allow card came to Rex.')
}
