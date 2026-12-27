// The Maestro flows in apps/maestro: what each one's header asks for, which ones a run takes, and in what order
// (docs/guides/test-stack/maestro.md). maestro-run.mjs runs them.
import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'

const root = resolve(import.meta.dirname, '..')
export const flowsDir = join(root, 'apps/maestro')

/**
 * A flow's tags, the `-e` variables its header names (KEY → value, null when a person must give it), whether it clears
 * the app's state, whether it runs alone (`# maestro-run: alone`), whether CI can't run it
 * (`# maestro-run: not in CI: <why>`) and the setup script it needs started first (`# maestro-run: setup <script>`).
 */
export function readFlow(text) {
  const [header] = text.split(/^---$/m)
  const tags = []
  let inTags = false
  for (const line of header.split('\n')) {
    if (/^tags:\s*$/.test(line)) inTags = true
    else if (inTags && /^\s+-\s+(\S+)/.test(line)) tags.push(line.match(/^\s+-\s+(\S+)/)[1])
    else if (inTags && line.trim() && !line.startsWith('#')) inTags = false
  }
  const env = {}
  for (const [, key, value] of header.matchAll(/-e ([A-Z][A-Z0-9_]*)=("[^"]*"|\S+)/g)) {
    if (key === 'HOST_PORT' || key === 'HOST_TOKEN') continue
    const path = value.match(/^"\$PWD\/([^"]+)"$/)
    env[key] = path ? join(root, path[1]) : null
  }
  const clearsState = text.split('\n').some((line) => /^\s*clearState:\s*true\b/.test(line))
  const alone = /^# maestro-run: alone\b/m.test(header)
  const notInCI = /^# maestro-run: not in CI\b/m.test(header)
  const setup = header.match(/^# maestro-run: setup (\S+)/m)?.[1] ?? null
  return { tags, env, clearsState, alone, notInCI, setup }
}

/** `flows` narrowed as `--ci`, `--state` and `--shard i/n` ask. */
export function narrow(flows, { ci, state, shard }) {
  if (state && state !== 'clearing' && state !== 'keeping') throw new Error(`--state is clearing or keeping, not ${state}.`)
  const kept = flows.filter((f) => !(ci && f.notInCI) && (!state || f.clearsState === (state === 'clearing')))
  if (!shard) return kept
  const [index, count] = shard.split('/').map(Number)
  if (!(Number.isInteger(index) && Number.isInteger(count) && index >= 1 && index <= count)) throw new Error(`--shard is <i>/<n> with i from 1 to n, not ${shard}.`)
  return kept.filter((_, at) => at % count === index - 1)
}

/** `runs`, `--repeat` times over (once without it). */
export function repeated(runs, value = '1') {
  if (!/^[1-9]\d*$/.test(value)) throw new Error(`--repeat is a whole number from 1, not ${value}.`)
  return Array.from({ length: Number(value) }, () => runs).flat()
}

/**
 * The runs `flows` need, in order: flows that keep the app's state, split so no two in one run name a variable for
 * different values; then each flow with a setup script (one phone at a time when it is `alone` too); then each flow
 * that runs alone (`alone`: one phone at a time); then those that clear the state. On one phone every flow is alone, so
 * those join the first runs, at their end.
 */
export function planRuns(flows, phones) {
  const runs = []
  const plan = (planned, more) => runs.push({ flows: planned, env: {}, clearsState: false, alone: false, setup: null, ...more })
  const own = (flow) => Object.fromEntries(Object.entries(flow.env).filter(([, v]) => v !== null))
  const alone = flows.filter((f) => f.alone && !f.clearsState && !f.setup)
  const shared = flows.filter((f) => !f.alone && !f.clearsState && !f.setup)
  for (const flow of phones > 1 ? shared : [...shared, ...alone]) {
    const fits = (run) => Object.entries(flow.env).every(([k, v]) => v === null || run.env[k] === undefined || run.env[k] === v)
    const run = runs.find(fits) ?? runs[plan([]) - 1]
    run.flows.push(flow)
    for (const [k, v] of Object.entries(flow.env)) if (v !== null) run.env[k] = v
  }
  for (const flow of flows.filter((f) => f.setup && !f.clearsState)) plan([flow], { env: own(flow), setup: flow.setup, alone: phones > 1 && flow.alone })
  if (phones > 1) for (const flow of alone) plan([flow], { env: own(flow), alone: true })
  const clearing = flows.filter((f) => f.clearsState)
  if (clearing.length) plan(clearing, { clearsState: true })
  return runs
}

/** The flows of `apps/maestro` carrying any of `tags`, or named in `files`; with `all`, every one. */
export function flowsWith(tags, files, all) {
  return readdirSync(flowsDir).filter((f) => f.endsWith('.yaml')).sort().map((file) => ({ file, ...readFlow(readFileSync(join(flowsDir, file), 'utf8')) }))
    .filter((flow) => all || files.includes(flow.file) || flow.tags.some((tag) => tags.includes(tag)))
}
