// The computer's answer to the phone that asks to pair (signed-out-pairing.yaml): the first pending request, as
// `codync-host access approve --phone-only` gives it, so this computer stays out of an account. Run once the phone
// shows what to compare; it throws while the host has no request yet, which the flow's retry asks again.
const call = (method, body) => {
  const res = http.post(`http://127.0.0.1:${HOST_PORT}/api/${method}`, {
    headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (res.status !== 200) throw new Error(`${method}: ${res.status} ${res.body}`)
  return json(res.body)
}
const request = call('pairingRequests', {}).requests[0]
if (!request) throw new Error('the host has no pairing request from the phone yet')
call('decidePairing', { requestId: request.requestId, approve: true, join: false })
