import assert from 'node:assert/strict'
import { test } from 'node:test'
import { BotComputersModel, ComputerWatch, type RemoteComputerCalls } from './bot-computers.ts'
import type { BotComputers, ComputerChange } from '../lib/bot-computers.ts'

const view = (computer = 'vps'): BotComputers => ({ inNetwork: true, cloud: false, computers: [{
  computer, computerId: 'c1', online: true, reach: 'ready', allowed: null, pending: null, computerUse: false, sandboxSupport: 'full', sandboxGaps: '', os: '', version: '',
  answeredAt: 0, jobs: [],
}] })

/** A host's answers, each call settled by the test. */
function fakeCalls(answers: { list?: () => Promise<BotComputers>; set?: (change: ComputerChange) => Promise<BotComputers>; stop?: () => Promise<unknown> }) {
  const sent: ComputerChange[] = []
  const calls = {
    list: () => answers.list?.() ?? Promise.resolve(view()),
    set: (_bot: string, change: ComputerChange) => {
      sent.push(change)
      return answers.set?.(change) ?? Promise.resolve(view())
    },
    stop: () => answers.stop?.() ?? Promise.resolve({}),
    browse: () => Promise.resolve([]),
  } as unknown as RemoteComputerCalls
  return { calls, sent }
}

const refusal = (status: number, message: string) => Object.assign(new Error(message), { status })

test('the rows show once read; a host without remote computers (404) shows no section', async () => {
  const shown = new BotComputersModel(fakeCalls({}).calls, 'b')
  assert.equal(shown.phase, 'loading')
  await shown.load()
  assert.equal(shown.phase, 'shown')
  assert.equal(shown.view?.computers[0]?.computer, 'vps')

  const older = new BotComputersModel(fakeCalls({ list: () => Promise.reject(refusal(404, 'unknown method')) }).calls, 'b')
  await older.load()
  assert.equal(older.phase, 'unsupported')
})

test("a failed read says why, but once rows showed they stay through a later one's failure", async () => {
  let fail = true
  const model = new BotComputersModel(fakeCalls({ list: () => (fail ? Promise.reject(refusal(0, "Can't reach your computer.")) : Promise.resolve(view())) }).calls, 'b')
  await model.load()
  assert.equal(model.phase, 'failed')
  assert.equal(model.error, "Can't reach your computer.")
  fail = false
  await model.load()
  assert.equal(model.phase, 'shown')
  fail = true
  await model.load()
  assert.equal(model.phase, 'shown', 'the last rows stay')
})

test("a change shows the host's answer; one it refuses keeps its words on that computer until the next", async () => {
  let refuse = true
  const { calls, sent } = fakeCalls({ set: () => (refuse ? Promise.reject(refusal(400, 'this computer has no lead bot')) : Promise.resolve(view('vps'))) })
  const model = new BotComputersModel(calls, 'b')
  await model.load()
  const asking = model.change({ computer: 'vps', on: true, shell: true })
  assert.equal(model.busy.has('vps'), true, 'busy while it goes')
  await asking
  assert.equal(model.busy.has('vps'), false)
  assert.equal(model.refused.get('vps'), 'this computer has no lead bot')
  refuse = false
  await model.change({ computer: 'vps', on: false })
  assert.equal(model.refused.has('vps'), false)
  assert.deepEqual(sent, [{ computer: 'vps', on: true, shell: true }, { computer: 'vps', on: false }])
})

test("a list asked before a change's answer doesn't put back what the change replaced", async () => {
  let answer: (v: BotComputers) => void = () => {}
  const { calls } = fakeCalls({ list: () => new Promise((resolve) => { answer = resolve }), set: () => Promise.resolve(view('after')) })
  const model = new BotComputersModel(calls, 'b')
  const listing = model.load()
  await model.change({ computer: 'vps', on: true })
  answer(view('before'))
  await listing
  assert.equal(model.view?.computers[0]?.computer, 'after')
})

test('the botComputers event reaches the views of that bot only, until they stop watching', () => {
  const watch = new ComputerWatch()
  const heard: string[] = []
  const stop = watch.watch('b1', () => heard.push('b1'))
  watch.watch('b2', () => heard.push('b2'))
  watch.tell('b1')
  stop()
  watch.tell('b1')
  watch.tell('b2')
  assert.deepEqual(heard, ['b1', 'b2'])
})

test('a link that came back makes every open Computer page read its rows again', () => {
  const watch = new ComputerWatch()
  const heard: string[] = []
  watch.watch('a', () => heard.push('a'))
  const stop = watch.watch('b', () => heard.push('b'))
  stop()
  watch.tellAll()
  assert.deepEqual(heard, ['a'])
})
