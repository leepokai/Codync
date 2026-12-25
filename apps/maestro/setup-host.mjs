// What the flows' setup scripts share (`# maestro-run: setup <script>`, docs/guides/test-stack/maestro.md): the host's
// API with the port and token the runner starts them with, and leaving nothing behind.
export const [port, token, home] = process.argv.slice(2)

const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }

/** One call of the host's API; throws what it answers when it refuses. */
export async function api(method, body = {}) {
  const res = await fetch(`http://127.0.0.1:${port}/api/${method}`, { method: 'POST', headers, body: JSON.stringify(body) })
  if (!res.ok) throw new Error(`${method}: ${res.status} ${await res.text()}`)
  return res.json()
}

/** Runs `cleanUp` once when the runner stops the script (or Ctrl-C does), and when the script fails. */
export function leavingNothing(cleanUp) {
  let ended
  const end = (code) => { ended ??= cleanUp().finally(() => process.exit(code)) }
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => end(0))
  process.on('uncaughtException', (error) => {
    console.error(error)
    end(1)
  })
}
