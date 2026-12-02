// Self-check for the Bash guard hook: node tools/hooks/bash-guard-test.mjs
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { selfMatching } from './bash-guard.mjs'

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

for (const bad of [
  'pkill -f "serve --port 19398"',
  'sleep 1; pkill -9 -f codync-host',
  'pkill -fl electron',
  'pkill --full "npm run dev"',
  'kill $(pgrep -f "serve --port 1")',
  'pgrep -f vite | xargs kill',
  'cd /x && pkill -f vite',
  'sudo pkill -f vite',
]) check(selfMatching(bad), `refuses: ${bad}`)
for (const ok of [
  'pkill -x "Codync Dev"',
  'pkill -f "[s]erve --port 19398"',
  'pgrep -fl vite',
  'node tools/stop-port.mjs 19398',
  'kill 1234',
  'git log --format=%f',
  'git commit -m "docs: never pkill -f serve again"',
  'echo "pkill -f vite" > notes.txt',
  'cat <<EOF\nuse stop-port, not pkill -f serve\nEOF',
]) check(!selfMatching(ok), `allows: ${ok}`)

// As Claude Code runs it: JSON on stdin, exit 2 and a message naming the fix.
const hook = fileURLToPath(new URL('./bash-guard.mjs', import.meta.url))
const call = (command) => spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Bash', tool_input: { command } }), encoding: 'utf8' })
let r = call('pkill -f "serve --port 19398"')
check(r.status === 2 && r.stderr.includes('stop-port.mjs'), `hook blocks with the fix: ${r.status} ${r.stderr}`)
r = call('ls')
check(r.status === 0, `hook passes other commands: ${r.status}`)

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('bash guard: all checks passed')
