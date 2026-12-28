// Helps `installed-connector.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`):
// installs a custom URL connector whose address answers nothing (so its page has a setup and an error to show, and no
// network is needed), or with `REMOVE` set removes it again.
function call(method, body) {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const NAME = 'Installed page e2e'
const copies = () => call('connectors', {}).items.filter((c) => c.name === NAME)

for (const c of copies()) call('removeConnector', { id: c.id })
if (typeof REMOVE === 'undefined') {
  call('installConnector', { name: NAME, command: null, url: 'http://127.0.0.1:9/mcp', env: {}, headers: {} })
  output.installed = { name: NAME }
}
