// A probe, not for the repository: has the setup script of `zz-walk-frozen.yaml` (GATE) do what `DO` names.
const res = http.post(`${GATE}${DO}`, { body: '{}' })
if (res.status !== 200) throw new Error(`${DO}: ${res.status} ${res.body}`)
