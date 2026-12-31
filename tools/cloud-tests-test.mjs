// The runs cloud-tests.mjs asks for, and what a computer refuses or lacks to test here: node tools/cloud-tests-test.mjs
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { androidRefusal } from './android-here.mjs'
import { choose, flowResults, report } from './cloud-tests.mjs'
import { desktopProblem } from './desktop-here.mjs'

const known = {
  flows: [
    { file: 'queue.yaml', tags: ['composer'], notInCI: false },
    { file: 'attach.yaml', tags: ['composer', 'attachments'], notInCI: false },
    { file: 'waking.yaml', tags: ['composer', 'cloud'], notInCI: true },
  ],
  classes: ['ChatLayoutTest'],
  since: 'f00',
}
/** Android's run with these inputs, the others empty. */
const android = (inputs) => ({ workflow: 'android-e2e.yml', inputs: { flows: '', instrumented: '', gradle: '', pictures: '', 'text-fit': '', ...inputs } })

test('tags become the flows CI can run, beside those named, each once; the others are said', () => {
  assert.deepEqual(choose({ tags: 'composer', flows: 'queue.yaml', instrumented: 'ChatLayoutTest#opens', gradle: ' all ' }, known), {
    runs: [android({ flows: 'queue.yaml,attach.yaml', instrumented: 'ChatLayoutTest#opens', gradle: 'all' })], leftOut: ['waking.yaml'],
  })
})

test('the host and Android each get a run of their own, and only the one asked for', () => {
  assert.deepEqual(choose({ rust: true, tags: 'attachments' }, known).runs, [
    { workflow: 'host.yml', inputs: { since: 'f00' } },
    android({ flows: 'attach.yaml' }),
  ])
  assert.deepEqual(choose({ rust: true }, known).runs.map((run) => run.workflow), ['host.yml'])
})

test('everything is asked for by name, never by leaving the choice out', () => {
  assert.deepEqual(choose({ 'all-android': true }, known).runs, [android({})])
  for (const asked of [{}, { tags: ' , ' }, { gradle: ' ' }, { 'all-android': true, tags: 'composer' }, { 'all-android': true, pictures: true }]) {
    assert.throws(() => choose(asked, known), /^Error: Usage/, JSON.stringify(asked))
  }
  assert.throws(() => choose({ tags: 'cloud' }, known), /CI can run no flow tagged cloud/)
})

test('the screens are compared with the commit the branch left dev at, and their texts measured, each only when asked for', () => {
  assert.deepEqual(choose({ pictures: true }, known).runs, [android({ pictures: 'f00' })])
  assert.deepEqual(choose({ 'text-fit': true, flows: 'queue.yaml' }, known).runs, [android({ flows: 'queue.yaml', 'text-fit': 'true' })])
})

test('Android\'s workflow takes every input it is started with, and none of them leaves it running everything', () => {
  const workflow = readFileSync(new URL('../.github/workflows/android-e2e.yml', import.meta.url), 'utf8')
  const taken = /^  workflow_dispatch:\n    inputs:\n((?: {6}.*\n)+)/m.exec(workflow)[1].match(/^ {6}[\w-]+(?=:)/gm).map((name) => name.trim())
  assert.deepEqual(taken, Object.keys(android({}).inputs))
  const whole = /^ {6}WHOLE: (.*)$/m.exec(workflow)[1]
  assert.deepEqual([...whole.matchAll(/!inputs\.([\w-]+)/g)].map(([, name]) => name), taken)
})

test('a name that is not there stops every run before it starts', () => {
  assert.throws(() => choose({ tags: 'nope' }, known), /No flow carries nope/)
  assert.throws(() => choose({ flows: 'waking.yaml' }, known), /CI can't run waking\.yaml/)
  assert.throws(() => choose({ rust: true, instrumented: 'GoneTest' }, known), /No instrumented test GoneTest/)
})

test('the report has each job that ran with its wait, and each flow by its last try', () => {
  const job = { name: 'host', conclusion: 'success', created_at: '2026-12-28T10:00:00Z', started_at: '2026-12-28T10:00:04Z', completed_at: '2026-12-28T10:03:04Z' }
  const flows = flowResults([{ flow: 'queue', ok: false }, { flow: 'attach', ok: true }, { flow: 'queue', ok: true }, { flow: 'late', ok: false, notRun: 'no pairing' }])
  assert.equal(report([job, { ...job, name: 'android', conclusion: 'skipped' }], flows), [
    '✅ host: success, queued 4 s, ran 3.0 min', '   ✅ queue (passed on its second try)', '   ✅ attach', '   ❌ late (not run: no pairing)',
  ].join('\n'))
})

test('Android is refused here, whatever the computer, and a reason lets it through', () => {
  assert.match(androidRefusal('Gradle', {}), /^Gradle doesn't start here.*cloud-tests\.mjs.*a fork/)
  assert.match(androidRefusal('Gradle', { CODYNC_ANDROID_HERE: '  ' }), /^Gradle/)
  for (const env of [{ CODYNC_ANDROID_HERE: 'asked for' }, { CI: 'true' }]) assert.equal(androidRefusal('Gradle', env), null)
})

const scratch = mkdtempSync(join(tmpdir(), 'cloud-tests-'))
after(() => rmSync(scratch, { recursive: true, force: true }))
const file = (name, text = '') => {
  writeFileSync(join(scratch, name), text)
  return join(scratch, name)
}

test('a Linux computer that can\'t start the desktop app is told what is missing', () => {
  // One that can; each case takes one thing away.
  const able = { os: 'linux', env: { DISPLAY: ':99' }, uid: 1000, checkout: '/home/dev/Codync/', restricted: file('restricted', '1\n'), profile: file('profile') }
  const bare = { ...able, profile: join(scratch, 'none') }
  assert.equal(desktopProblem(able), null)
  assert.equal(desktopProblem({ ...able, env: { WAYLAND_DISPLAY: 'wayland-0' } }), null)
  assert.match(desktopProblem({ ...able, uid: 0 }), /root/)
  assert.match(desktopProblem({ ...able, env: {} }), /no display.*Xvfb/)
  assert.match(desktopProblem(bare), /AppArmor.*codync-dev-app/)
  assert.match(desktopProblem({ ...able, checkout: '/srv/Codync/' }), /home folder.*\/srv\/Codync/)
  // Without Ubuntu's restriction there is nothing to install, and neither Windows nor a Mac has these.
  assert.equal(desktopProblem({ ...bare, restricted: file('open', '0\n') }), null)
  assert.equal(desktopProblem({ ...bare, checkout: '/srv/Codync/', restricted: join(scratch, 'none') }), null)
  for (const os of ['win32', 'darwin']) assert.equal(desktopProblem({ ...bare, os, env: {}, uid: undefined }), null)
})
