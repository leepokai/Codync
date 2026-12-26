// A screenshot driver may itself launch more processes (npx, Playwright, the Gradle wrapper). Stop that
// group and wait for its pipes to close before the caller removes the checkout the driver was writing to.
import { spawn } from 'node:child_process'
import { constants } from 'node:os'

/** A signal that aborts when this process is told to end: what it started unwinds first. */
export function interruptible() {
  const running = new AbortController()
  const stop = (name) => {
    process.exitCode = 128 + constants.signals[name]
    running.abort()
  }
  process.on('SIGINT', stop).on('SIGTERM', stop)
  return running.signal
}

/** Runs a command in the folder `cwd`, with `env` beside this process's own, and returns what it printed; when it fails, prints of that what `said` leaves. */
export async function command(file, args, { cwd, signal, env, maxBuffer = 1 << 26, said = (output) => output }) {
  signal?.throwIfAborted()
  const group = process.platform !== 'win32'
  const child = spawn(file, args, { cwd, env: { ...process.env, ...env }, detached: group, stdio: ['ignore', 'pipe', 'pipe'] })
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
    if (failure || status !== 0) {
      console.error(said(output))
      throw new Error(`${file} ${args.join(' ')} failed in ${cwd}: ${failure?.message ?? `it exited with ${status}`}`)
    }
    return output
  } finally {
    clearTimeout(escalation)
    signal?.removeEventListener('abort', stop)
  }
}
