// A screenshot driver may itself launch more processes (npx, Playwright, the Gradle wrapper). Stop that
// group and wait for its pipes to close before the caller removes the checkout the driver was writing to.
import { spawn } from 'node:child_process'

/** Runs it and returns what it printed; one that fails throws with that as `output`. */
export async function command(file, args, { cwd, signal, env, maxBuffer = 1 << 26 }) {
  signal?.throwIfAborted()
  const group = process.platform !== 'win32'
  const child = spawn(file, args, { cwd, env, detached: group, stdio: ['ignore', 'pipe', 'pipe'] })
  let output = '', failure, escalation
  const kill = (name) => {
    if (!child.pid) return
    if (!group) return child.kill(name)
    try {
      process.kill(-child.pid, name)
    } catch (error) {
      if (error.code !== 'ESRCH') failure = error
    }
  }
  const stop = () => {
    if (escalation) return
    kill('SIGTERM')
    escalation = setTimeout(() => kill('SIGKILL'), 5000)
  }
  signal?.addEventListener('abort', stop, { once: true })
  for (const pipe of [child.stdout, child.stderr]) {
    pipe.setEncoding('utf8').on('data', (text) => {
      if (output.length < maxBuffer) output += text
      else if (!failure) {
        failure = new Error(`${file} produced too much output`)
        stop()
      }
    })
  }
  try {
    child.once('error', (error) => { failure = error })
    const status = await new Promise((done) => child.once('close', done))
    signal?.throwIfAborted()
    if (failure || status !== 0) throw Object.assign(failure ?? new Error(`${file} exited with ${status}`), { output })
    return output
  } finally {
    clearTimeout(escalation)
    signal?.removeEventListener('abort', stop)
  }
}
