// A probe, not for the repository: waits for the thread `zz-walk-4-folder.yaml` started to work in ADD_DIR, the folder it browsed to.
const res = () => http.post(`http://127.0.0.1:${HOST_PORT}/api/updateBot`, {
  headers: { Authorization: `Bearer ${HOST_TOKEN}`, 'Content-Type': 'application/json' },
  body: JSON.stringify({ id: output.bot.id }),
})
const task = () => (json(res().body).bot.work || []).find((t) => t.title.startsWith(output.bot.message))
let found = null
for (let tries = 0; tries < 40 && !(found && found.folder); tries++) {
  found = task()
  const stop = Date.now() + 500
  while (Date.now() < stop) {}
}
if (!found || !String(found.folder).endsWith(ADD_DIR.split('/').filter(Boolean).slice(-2).join('/'))) throw new Error(`the thread works in ${found && found.folder}`)
console.log(`the thread works in ${found.folder.split('/').slice(-2).join('/')}`)
