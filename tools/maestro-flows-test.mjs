// Checks tools/maestro-flows.mjs: what it reads from a flow's header, and how it splits flows into runs.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { narrow, planRuns, readFlow, repeated } from './maestro-flows.mjs'

const flow = (env, clearsState = false, file = 'f.yaml', alone = false) => ({ file, tags: [], env, clearsState, alone })

// A header's tags, the stand-ins it names (paths under the checkout) and the values only a person gives.
const read = readFlow(`# Runs it:
#   maestro test -e HOST_PORT=<port> -e HOST_TOKEN="$(cat t)" -e TASK_AGENT="$PWD/host/tests/fixtures/work_agent.py" \\
#     -e LOGIN_PROFILE=<login profile> apps/maestro
appId: x
tags:
  - tasks
  - smoke
---
- launchApp:
    clearState: true
`)
assert.deepEqual(read.tags, ['tasks', 'smoke'])
assert.equal(read.clearsState, true)
assert.equal(read.env.LOGIN_PROFILE, null)
assert.match(read.env.TASK_AGENT, /host\/tests\/fixtures\/work_agent\.py$/)
assert.equal('HOST_PORT' in read.env, false)
// clearState named only in a comment doesn't clear.
assert.equal(readFlow('# welcome, whose clearState undoes that\nappId: x\n---\n- launchApp\n').clearsState, false)

// Flows naming one variable for different scripts go in runs of their own; those that clear state come last.
const runs = planRuns([flow({ FIXTURE_AGENT: '/a' }, false, 'a'), flow({}, true, 'w'), flow({ FIXTURE_AGENT: '/b' }, false, 'b'), flow({ FIXTURE_AGENT: '/a', TASK_AGENT: '/t' }, false, 'c')], 1)
assert.deepEqual(runs.map((r) => r.flows.map((f) => f.file)), [['a', 'c'], ['b'], ['w']])
assert.deepEqual(runs[0].env, { FIXTURE_AGENT: '/a', TASK_AGENT: '/t' })
assert.equal(runs.at(-1).clearsState, true)

// A flow that runs alone gets a run of its own, after the shared runs and before those that clear state.
assert.equal(readFlow('# maestro-run: alone. It reads the host\'s usage.\nappId: x\n---\n- launchApp\n').alone, true)
const withAlone = [flow({}, true, 'w'), flow({ TASK_AGENT: '/t' }, false, 'u', true), flow({}, false, 'a'), flow({}, false, 'h', true)]
const alone = planRuns(withAlone, 2)
assert.deepEqual(alone.map((r) => [r.flows.map((f) => f.file), r.alone]), [[['a'], false], [['u'], true], [['h'], true], [['w'], false]])
assert.deepEqual(alone[1].env, { TASK_AGENT: '/t' })
// On one phone nothing runs beside it, so it ends the shared run instead of starting Maestro once more.
const onOne = planRuns(withAlone, 1)
assert.deepEqual(onOne.map((r) => r.flows.map((f) => f.file)), [['a', 'u', 'h'], ['w']])
assert.deepEqual(onOne[0].env, { TASK_AGENT: '/t' })

// A flow with a setup script gets a run of its own, after the shared runs and before those that run alone; the script's
// `-e` line becomes the run's variables.
const setupFlow = readFlow('# maestro-run: setup chain-continue-setup.mjs\nappId: x\n---\n- launchApp\n')
assert.equal(setupFlow.setup, 'chain-continue-setup.mjs')
assert.equal(read.setup, null)
const withSetup = planRuns([flow({}, false, 'h', true), { ...flow({}, false, 's'), setup: 'x.mjs' }, flow({}, false, 'a')], 2)
assert.deepEqual(withSetup.map((r) => [r.flows.map((f) => f.file), r.setup]), [[['a'], null], [['s'], 'x.mjs'], [['h'], null]])
// One that runs alone too has its phones one after the other.
assert.deepEqual([1, 2].map((phones) => planRuns([{ ...flow({}, false, 's', true), setup: 'x.mjs' }], phones)[0].alone), [false, true])

// A burn-in runs each run again, in order; without --repeat, once.
assert.deepEqual(repeated(['a', 'b'], '3'), ['a', 'b', 'a', 'b', 'a', 'b'])
assert.deepEqual(repeated(['a']), ['a'])
assert.throws(() => repeated(['a'], '0'), /--repeat is a whole number from 1/)

// What CI narrows: the flows it can't run, one kind of state at a time, a shard.
assert.equal(readFlow('# maestro-run: not in CI: needs a real account.\nappId: x\n---\n- launchApp\n').notInCI, true)
assert.equal(read.notInCI, false)
const many = ['a', 'b', 'c', 'd', 'e'].map((file) => ({ ...flow({}, file === 'e', file), notInCI: file === 'b' }))
const names = (options) => narrow(many, options).map((f) => f.file)
assert.deepEqual(names({}), ['a', 'b', 'c', 'd', 'e'])
assert.deepEqual(names({ ci: true, state: 'keeping' }), ['a', 'c', 'd'])
assert.deepEqual(names({ ci: true, state: 'keeping', shard: '2/2' }), ['c'])
assert.deepEqual(names({ state: 'clearing' }), ['e'])
// A mistyped choice stops the run instead of passing with nothing run.
for (const options of [{ shard: '7/6' }, { shard: '0/6' }, { shard: 'x' }, { state: 'clear' }]) assert.throws(() => narrow(many, options))

// Every flow in apps/maestro reads, and the smoke flows are the ones that clear state.
const dir = resolve(import.meta.dirname, '../apps/maestro')
for (const file of readdirSync(dir).filter((f) => f.endsWith('.yaml'))) {
  const f = readFlow(readFileSync(join(dir, file), 'utf8'))
  if (f.tags.includes('smoke')) assert.equal(f.clearsState, true, `${file}: a smoke flow that keeps the app's state would run beside the area flows`)
  // A stand-in agent its scripts start is named in its own header: run without the flow that names it (another shard,
  // --flows), the script would start `python3 'undefined'` (outside-limit.yaml and thinking-orb.yaml on CI, 2026-12-11).
  const text = readFileSync(join(dir, file), 'utf8')
  const scripts = [...new Set(text.match(/[\w-]+\.js\b/g) ?? [])].filter((s) => existsSync(join(dir, s)))
  const used = new Set([text, ...scripts.map((s) => readFileSync(join(dir, s), 'utf8'))].flatMap((t) => t.match(/\b[A-Z][A-Z0-9]*_AGENT\b/g) ?? []))
  for (const name of used) assert.ok(f.env[name], `${file}: its scripts start ${name}; name it in the header as -e ${name}="$PWD/host/tests/…"`)
}

// Every flow is run by a CI job (its shards take each one not marked `not in CI`: ci-burn-in-test.mjs), or its header
// says why none does; a flow that asks for a value nobody gives it in CI would pass there with nothing checked, as
// usage-logins.yaml did until 2026-12-25.
const root = resolve(import.meta.dirname, '..')
const source = (path) => (existsSync(join(root, path)) ? readFileSync(join(root, path), 'utf8') : '')
const workflowDir = join(root, '.github/workflows')
const workflows = readdirSync(workflowDir).map((file) => readFileSync(join(workflowDir, file), 'utf8')).join('\n')
const flowScript = source('tools/ci-e2e-flows.sh')
// A line that runs the script, not a comment naming it.
const runsIt = (text, script) => text.split('\n').some((line) => !line.trim().startsWith('#') && line.includes(script))
const inWorkflows = (script) => runsIt(workflows, script) || (runsIt(workflows, 'tools/ci-e2e-flows.sh') && runsIt(flowScript, script))

/** What is wrong with how CI treats the flow `file`, or null. */
function unrunInCI(file, text, scriptText = source, reached = inWorkflows) {
  const f = readFlow(text)
  if (f.notInCI) {
    const why = text.match(/^# maestro-run: not in CI: (\S.*)$/m)?.[1]
    if (!why) return `${file}: no CI job runs it; say why in its header (# maestro-run: not in CI: <why>)`
    const script = why.match(/(tools\/[\w-]+\.sh) runs it/)?.[1]
    if (script && !(runsIt(scriptText(script), file) && reached(script))) return `${file}: its header says ${script} runs it, but that script doesn't name it or no workflow runs the script`
    return null
  }
  const given = flowScript.match(/^export (.+)$/m)[1].split(' ')
  const asked = Object.entries(f.env).filter(([key, value]) => value === null && !given.includes(key)).map(([key]) => key)
  if (asked.length) return `${file}: CI gives it no ${asked.join(', ')}; make it in a setup script, or mark the flow # maestro-run: not in CI: <why>`
  if (f.setup && !existsSync(join(dir, f.setup))) return `${file}: no ${f.setup} beside it`
  return null
}
const header = (line) => `${line}\nappId: x\n---\n- launchApp\n`
assert.equal(unrunInCI('a.yaml', header('# Plain.')), null)
assert.equal(unrunInCI('a.yaml', header('# maestro-run: not in CI: needs a provider key.')), null)
assert.match(unrunInCI('a.yaml', header('# maestro-run: not in CI')), /say why/)
assert.match(unrunInCI('a.yaml', header('# maestro-run: -e LOGIN_PROFILE=<id>')), /CI gives it no LOGIN_PROFILE/)
assert.match(unrunInCI('a.yaml', header('# maestro-run: setup nowhere.mjs')), /no nowhere\.mjs/)
const byScript = header('# maestro-run: not in CI: tools/x.sh runs it.')
assert.equal(unrunInCI('a.yaml', byScript, () => 'run a.yaml', () => true), null)
assert.match(unrunInCI('a.yaml', byScript, () => '# a.yaml', () => true), /doesn't name it/)
assert.match(unrunInCI('a.yaml', byScript, () => 'run a.yaml', () => false), /no workflow runs/)
assert.deepEqual(readdirSync(dir).filter((f) => f.endsWith('.yaml')).map((file) => unrunInCI(file, readFileSync(join(dir, file), 'utf8'))).filter(Boolean), [])

console.log('maestro-flows: ok')
