// Checks tools/maestro-run.mjs: what it reads from a flow's header, and how it splits flows into runs.
import { spawnSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { androidPair, driverLost, failedFlows, needsReboot, narrow, outcomes, planRuns, readFlow, reduceMotionBack, repeated, retryCount, setupEnv, setupReady } from './maestro-run.mjs'

const flow = (env, clearsState = false, file = 'f.yaml', alone = false) => ({ file, tags: [], env, clearsState, alone })

// Missing Maestro must give the same actionable requirement as an unsupported CLI version.
const missingCli = spawnSync(process.execPath, [join(import.meta.dirname, 'maestro-run.mjs'), '--android-sandboxes', 'a,b', '--tags', 'onboarding', '--dry-run'], {
  env: { ...process.env, PATH: '', CI: '' }, encoding: 'utf8',
})
assert.equal(missingCli.status, 1)
assert.match(missingCli.stderr, /requires local Apple Silicon Maestro 2\.13\.0/)

// Two named sandboxes divide the selected flows once. No alias may share a host or device.
const boxes = ['a', 'b'].map((name, i) => ({ name, token: name, serial: `emulator-${5554 + 2 * i}`, port: 19300 + i }))
const selected = ['a.yaml', 'b.yaml', 'c.yaml'].map((file) => flow({}, false, file))
const pair = androidPair(boxes, selected)
assert.deepEqual(pair.map(({ box, ids, flows }) => [box.name, ...ids, ...flows.map((f) => f.file)]),
  [['a', 'emulator-5554', 'a.yaml', 'c.yaml'], ['b', 'emulator-5556', 'b.yaml']])
for (const key of Object.keys(boxes[0])) {
  for (const value of [null, boxes[0][key]]) {
    assert.throws(() => androidPair([boxes[0], { ...boxes[1], [key]: value }], selected), /Missing or shared/)
  }
}
assert.throws(() => androidPair(boxes.slice(1), selected), /two Android/)
assert.throws(() => androidPair(boxes, selected.slice(1, 2)), /two flows/)
for (const special of [{ alone: true }, { setup: 'helper.mjs' }]) {
  assert.throws(() => androidPair(boxes, [...selected, special]), /separately/)
}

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

// After the flows that clear the app, a simulator's Reduce Motion goes back to what it was, unset included.
assert.deepEqual(reduceMotionBack(null), ['delete', 'com.apple.Accessibility', 'ReduceMotionEnabled'])
assert.deepEqual(reduceMotionBack('0\n'), ['write', 'com.apple.Accessibility', 'ReduceMotionEnabled', '-bool', 'false'])
assert.equal(reduceMotionBack('1\n').at(-1), 'true')

// Flows naming one variable for different scripts go in runs of their own; those that clear state come last.
const runs = planRuns([flow({ FIXTURE_AGENT: '/a' }, false, 'a'), flow({}, true, 'w'), flow({ FIXTURE_AGENT: '/b' }, false, 'b'), flow({ FIXTURE_AGENT: '/a', TASK_AGENT: '/t' }, false, 'c')])
assert.deepEqual(runs.map((r) => r.flows.map((f) => f.file)), [['a', 'c'], ['b'], ['w']])
assert.deepEqual(runs[0].env, { FIXTURE_AGENT: '/a', TASK_AGENT: '/t' })
assert.equal(runs.at(-1).clearsState, true)

// A flow that runs alone gets a run of its own, after the shared runs and before those that clear state.
assert.equal(readFlow('# maestro-run: alone. It reads the host\'s usage.\nappId: x\n---\n- launchApp\n').alone, true)
const alone = planRuns([flow({}, true, 'w'), flow({ TASK_AGENT: '/t' }, false, 'u', true), flow({}, false, 'a'), flow({}, false, 'h', true)])
assert.deepEqual(alone.map((r) => [r.flows.map((f) => f.file), r.alone]), [[['a'], false], [['u'], true], [['h'], true], [['w'], false]])
assert.deepEqual(alone[1].env, { TASK_AGENT: '/t' })

// A flow with a setup script gets a run of its own, after the shared runs and before those that run alone; the script's
// `-e` line becomes the run's variables.
const setupFlow = readFlow('# maestro-run: setup chain-continue-setup.mjs\nappId: x\n---\n- launchApp\n')
assert.equal(setupFlow.setup, 'chain-continue-setup.mjs')
assert.equal(read.setup, null)
const withSetup = planRuns([flow({}, false, 'h', true), { ...flow({}, false, 's'), setup: 'x.mjs' }, flow({}, false, 'a')])
assert.deepEqual(withSetup.map((r) => [r.flows.map((f) => f.file), r.setup]), [[['a'], null], [['s'], 'x.mjs'], [['h'], null]])
assert.deepEqual(setupEnv('ready\n-e CHAIN_IOS=abc -e CHAIN_ANDROID=d-1\n'), { CHAIN_IOS: 'abc', CHAIN_ANDROID: 'd-1' })
// Ready only on a whole line: a chunk that ends mid-line would cut the last value short.
assert.equal(setupReady('-e CHAIN_IOS=abc -e CHAIN_AND'), false)
assert.equal(setupReady('-e CHAIN_IOS=abc -e CHAIN_ANDROID=d-1\n'), true)
assert.equal(setupReady('rea'), false)
assert.equal(setupReady('ready\n'), true)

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
assert.equal(retryCount(), 0)
assert.equal(retryCount('2'), 2)
for (const bad of ['-1', '1.5', 'x', '']) assert.throws(() => retryCount(bad))
for (const options of [{ shard: '7/6' }, { shard: '0/6' }, { shard: 'x' }, { state: 'clear' }]) assert.throws(() => narrow(many, options))

// A retry runs only what the report says failed.
assert.deepEqual(failedFlows('<testsuite><testcase id="a" name="a" status="SUCCESS"/><testcase id="b" name="b" status="ERROR"><failure>no</failure></testcase><testcase id="c" name="c" status="SUCCESS"></testcase></testsuite>'), ['b'])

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

// Each flow's outcome per attempt for the job summary: from the JUnit report; with none, a failed attempt failed them all.
const junit = '<testsuite><testcase id="a" name="a"></testcase><testcase id="b" name="b"><failure>x</failure></testcase></testsuite>'
assert.deepEqual(outcomes(['/f/a.yaml', '/f/b.yaml'], junit, false), [{ flow: 'a.yaml', ok: true }, { flow: 'b.yaml', ok: false }])
assert.deepEqual(outcomes(['/f/a.yaml'], null, true), [{ flow: 'a.yaml', ok: true }])
assert.deepEqual(outcomes(['/f/a.yaml'], null, false), [{ flow: 'a.yaml', ok: false, unreported: true }])
assert.deepEqual(outcomes(['/f/a.yaml'], '<testsuite></testsuite>', false), [{ flow: 'a.yaml', ok: false, unreported: true }])

console.log('maestro-run: ok')

// A report whose driver went away mid-run asks for a fresh simulator; an ordinary failure doesn't.
assert.equal(driverLost('<failure message="Unable to set permissions for app x: Failed to connect to /127.0.0.1:7001"/>'), true)
assert.equal(driverLost('<failure message="Unable to launch app com.pokai.Codync.ios.dev"/>'), true)
assert.equal(driverLost('<failure message="Assertion is false: &quot;4 / 12&quot; is visible"/>'), false)
assert.equal(driverLost(null), false)
// A retry gets a fresh boot even when the report names no driver error; the last attempt only when it does.
const failedCheck = [{ flow: 'a.yaml', ok: false }]
assert.equal(needsReboot(1, failedCheck, '<failure message="Assertion is false"/>'), true)
assert.equal(needsReboot(0, failedCheck, '<failure message="Assertion is false"/>'), false)
assert.equal(needsReboot(0, failedCheck, '<failure message="Failed to connect to /127.0.0.1:7001"/>'), true)
