// Helps `catalog-added.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`): adds a
// catalog skill that isn't installed yet and names it, so the flow can remove it in the app.
function call(method, body) {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const installed = call('skills', {}).items.map((s) => s.id)
const skill = call('marketSkills', {}).items.find((s) => s.installedId && !installed.includes(s.installedId))
if (!skill) throw new Error('no catalog skill left to add')
call('installSkill', { source: skill.source })
output.skill = skill.name
