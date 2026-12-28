// Helps `cloud-assistants.yaml`, on the host the phone is paired with (HOST_PORT and HOST_TOKEN, passed with `-e`):
// the flow needs the account's ChatGPT and Claude apps on the host (chatgpt@cloud and claude@cloud), as the account's
// cloud gives them; stops at once when they aren't there.
const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/networkView`, {
  headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
  body: '{}',
})
if (res.status !== 200) throw new Error(`networkView: ${res.status} ${res.body}`)
const addresses = (json(res.body).cloudAssistants || []).map((a) => a.address)
if (!addresses.includes('chatgpt') || !addresses.includes('claude')) {
  throw new Error(`The host has no chatgpt and claude cloud assistants (it has: ${addresses.join(', ') || 'none'}); seed them first`)
}
