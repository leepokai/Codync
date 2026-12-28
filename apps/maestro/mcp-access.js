// Gives an outside app MCP access on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`),
// as the computer does, for `mcp-access.yaml`: its name in `output.label`, its id in `output.id`. `EXPECT` ("revoked")
// checks the host took its access away; `CLEANUP`, when the flow completes, revokes it if it is still let in.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const mine = () => api('mcpClients', {}).clients.find((c) => c.id === output.id)

if (typeof CLEANUP !== 'undefined') {
  if (output.id && mine() && mine().revokedAt == null) api('mcpClientRevoke', { id: output.id })
} else if (typeof EXPECT !== 'undefined') {
  const app = mine()
  if (app && app.revokedAt == null) throw new Error(`${output.label} still has access`)
} else {
  // Each phone's run names its own app on the one host.
  output.label = `Phone check ${Math.random().toString(36).slice(2, 6)}`
  output.id = api('mcpClientCreate', { label: output.label }).client.id
}
