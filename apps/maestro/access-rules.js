// Helps `access-rules.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`).
// Sets every session on the computer to Read only (`session:* → * read`), a rule of the user's, so the phones show the
// access rules card; `CLEANUP`, when the flow completes, puts back the table as it was.
const api = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const table = (groups) =>
  groups.flatMap((g) => g.rows.map((r) => (r.network ? { from: r.from, to: r.to, access: r.access, network: r.network } : { from: r.from, to: r.to, access: r.access })))

if (typeof CLEANUP !== 'undefined') {
  if (output.accessRules) api('setAccessRules', { rows: output.accessRules })
} else {
  const rows = table(api('networkView', {}).accessRules)
  output.accessRules = rows
  const others = rows.filter((r) => !(r.from === 'session:*' && r.to === '*'))
  api('setAccessRules', { rows: [...others, { from: 'session:*', to: '*', access: 'read' }] })
}
