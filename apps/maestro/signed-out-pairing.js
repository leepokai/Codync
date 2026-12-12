// A fresh pairing link from the host the phone pairs with (HOST_PORT and HOST_TOKEN, passed with `-e`), made right
// before the flow types it, so
// every try has a fresh one.
const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/pairing`, {
  headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
  body: JSON.stringify({}),
})
if (res.status !== 200) throw new Error(`pairing: ${res.status} ${res.body}`)
output.pairingUrl = json(res.body).pairingUrl
