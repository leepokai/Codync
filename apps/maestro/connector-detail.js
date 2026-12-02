// Helps `connector-detail.yaml` and `connector-request.yaml`, on the host the phone is paired with (HOST_PORT and
// HOST_TOKEN, passed with `-e`): picks a local catalog connector with nothing to fill in (a remote one would open its
// sign-in page on Connect) that a search for its name shows once, and removes any copy of it and of GitHub's (whose Runs
// and keys the page shows before connecting). `INSTALLED` (`0` or `1`) checks how many copies the host has of it, or of
// `REGISTRY_NAME` when that is given.
const GITHUB = 'io.github.github/github-mcp-server'
function call(method, body) {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const copies = (name) => call('connectors', {}).items.filter((c) => c.registryName === name)

if (typeof INSTALLED !== 'undefined') {
  const name = typeof REGISTRY_NAME !== 'undefined' ? REGISTRY_NAME : output.connector.name
  const n = copies(name).length
  if (n !== Number(INSTALLED)) throw new Error(`the host has ${n} copies of ${name}, not ${INSTALLED}`)
} else {
  const keyless = call('marketConnectors', { search: '', cursor: '' }).items.filter((i) =>
    i.options.length === 1 && i.options[0].kind !== 'remote' && i.options[0].inputs.length === 0 && !i.options[0].missing && i.description)
  const item = keyless.slice(0, 6).find((c) =>
    call('marketConnectors', { search: c.name, cursor: '' }).items.filter((i) => i.title === c.title && i.description === c.description).length === 1)
  if (!item) throw new Error('no local catalog connector without keys that its search shows once')
  for (const c of [...copies(item.name), ...copies(GITHUB)]) call('removeConnector', { id: c.id })
  output.connector = { name: item.name, title: item.title }
  output.github = GITHUB
}
