// A probe, not for the repository: what zz-two-computers.yaml has done on its second computer (LAPTOP, the address
// zz-two-computers-setup.mjs answers at): `DO` names it.
const res = http.post(`${LAPTOP}${DO}`, { body: '{}' })
if (res.status !== 200) throw new Error(`${DO}: ${res.status} ${res.body}`)
const answer = json(res.body)
if (DO === '/pair') output.pairingUrl = answer.pairingUrl
if (DO === '/approve') output.approved = answer.approved
