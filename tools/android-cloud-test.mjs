// Android's cloud runs and the refusal that sends a Mac there: node tools/android-cloud-test.mjs
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { choose, flowResults, report } from './android-cloud.mjs'
import { androidRefusal } from './android-here.mjs'

const known = {
  flows: [
    { file: 'queue.yaml', tags: ['composer'], notInCI: false },
    { file: 'attach.yaml', tags: ['composer', 'attachments'], notInCI: false },
    { file: 'waking.yaml', tags: ['composer', 'cloud'], notInCI: true },
  ],
  classes: ['ChatLayoutTest'],
}

test('tags become the flows CI can run, beside those named, each once; the others are said', () => {
  assert.deepEqual(choose({ tags: 'composer', flows: 'queue.yaml', instrumented: 'ChatLayoutTest#opens', gradle: ' all ' }, known), {
    inputs: { flows: 'queue.yaml,attach.yaml', instrumented: 'ChatLayoutTest#opens', gradle: 'all' }, leftOut: ['waking.yaml'],
  })
})

test('everything is asked for by name, never by leaving the choice out', () => {
  assert.deepEqual(choose({ all: true }, known).inputs, { flows: '', instrumented: '', gradle: '' })
  for (const asked of [{}, { tags: ' , ' }, { gradle: ' ' }, { all: true, tags: 'composer' }]) assert.throws(() => choose(asked, known), /^Error: Usage/)
  assert.throws(() => choose({ tags: 'cloud' }, known), /CI can run no flow tagged cloud/)
})

test('a name that is not there stops the run before it starts', () => {
  assert.throws(() => choose({ tags: 'nope' }, known), /No flow carries nope/)
  assert.throws(() => choose({ flows: 'waking.yaml' }, known), /CI can't run waking\.yaml/)
  assert.throws(() => choose({ instrumented: 'GoneTest' }, known), /No instrumented test GoneTest/)
})

test('the report has each job that ran with its wait, and each flow by its last try', () => {
  const job = { name: 'host', conclusion: 'success', created_at: '2026-12-28T10:00:00Z', started_at: '2026-12-28T10:00:04Z', completed_at: '2026-12-28T10:03:04Z' }
  const flows = flowResults([{ flow: 'queue', ok: false }, { flow: 'attach', ok: true }, { flow: 'queue', ok: true }, { flow: 'late', ok: false, notRun: 'no pairing' }])
  assert.equal(report([job, { ...job, name: 'android', conclusion: 'skipped' }], flows), [
    '✅ host: success, queued 4 s, ran 3.0 min', '   ✅ queue (passed on its second try)', '   ✅ attach', '   ❌ late (not run: no pairing)',
  ].join('\n'))
})

test('Android is refused on a Mac alone, and a reason lets it through', () => {
  assert.match(androidRefusal('Gradle', { env: {}, os: 'darwin' }), /^Gradle doesn't start on a Mac.*android-cloud\.mjs/)
  assert.match(androidRefusal('Gradle', { env: { CODYNC_ANDROID_HERE: '  ' }, os: 'darwin' }), /^Gradle/)
  for (const [env, os] of [[{ CODYNC_ANDROID_HERE: 'asked for' }, 'darwin'], [{ CI: 'true' }, 'darwin'], [{}, 'linux'], [{}, 'win32']]) assert.equal(androidRefusal('Gradle', { env, os }), null)
})
