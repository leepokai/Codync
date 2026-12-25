// Helps `cloud-assistants.yaml`: asks the stand-in cloud (cloud-assistants-setup.mjs, whose address the runner passes as
// STAND_IN_CLOUD) to put both assistants and ChatGPT's letter on the host. `output.seeded` says they are there; the
// stand-in holds each answer for up to five seconds.
const res = http.post(`${STAND_IN_CLOUD}/seed`, { headers: { 'Content-Type': 'application/json' }, body: '{}' })
if (res.status !== 200) throw new Error(`The stand-in cloud: ${res.status} ${res.body}`)
output.seeded = json(res.body).ready
