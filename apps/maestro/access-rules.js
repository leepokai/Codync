// Helps `access-rules.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`).
// Changes three defaults, which are rules of the user's, so the phones show the access rules card: every session on the
// computer to Read only (`session:* → *`), any app to Ask (`app:* → *`) and the computer's own row to Auto. `CLEANUP`,
// when the flow completes, puts back the table as it was.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const table = (groups) =>
  // Not the rows the host filled in for the apps that follow the default: sent back, they would be rules of their own.
  groups.flatMap((g) => g.rows.filter((r) => !r.inherited).map((r) => (r.network ? { from: r.from, to: r.to, access: r.access, network: r.network } : { from: r.from, to: r.to, access: r.access })))

if (typeof CLEANUP !== 'undefined') {
  if (output.accessRules) api('setAccessRules', { rows: output.accessRules, local: output.localAccess })
} else {
  const groups = api('networkView', {}).accessRules
  const rows = table(groups)
  output.localAccess = groups.find((g) => g.kind === 'local').access
  output.accessRules = rows
  const others = rows.filter((r) => !((r.from === 'session:*' || r.from === 'app:*') && r.to === '*'))
  const changed = [{ from: 'session:*', to: '*', access: 'read' }, { from: 'app:*', to: '*', access: 'ask' }]
  api('setAccessRules', { rows: [...others, ...changed], local: 'auto' })
}
