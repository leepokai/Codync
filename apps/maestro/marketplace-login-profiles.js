// Helps `marketplace-login-profiles.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with
// `-e`): names an installed agent that takes login profiles, or none, and the flow sits out. Nothing is added or changed.
const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/hello`, {
  headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
  body: '{}',
})
if (res.status !== 200) throw new Error(`hello: ${res.status} ${res.body}`)
const backends = json(res.body).backends
const agent = backends.find((b) => b.installed && b.loginProfiles && b.agentMcp) || backends.find((b) => b.installed && b.loginProfiles)
output.agent = agent ? agent.name : null
output.agentMcp = Boolean(agent && agent.agentMcp)
