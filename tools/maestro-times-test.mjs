// Checks tools/maestro-times.mjs: the shards of a phone suite end together by the times earlier runs recorded, hold every
// flow once, come out the same each time, and still hold every flow when the times can't be read.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import test from 'node:test'
import { readRuns, split, withRun } from './maestro-times.mjs'

const flows = (...files) => files.map((file) => ({ file, setup: null }))
const took = (seconds, run = '1') => [{ run, seconds }]
const passed = (seconds) => Object.entries(seconds).map(([flow, s]) => ({ flow, ok: true, seconds: s, attempt: 1 }))

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), 'maestro-times-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

test('the longest flows go first, each to the shard with the least so far', () => {
  const runs = took({ a: 10, b: 100, c: 60, d: 50 })
  assert.deepEqual(split(flows('a', 'b', 'c', 'd'), 2, runs), [['a', 'b'], ['c', 'd']])
})

test('each flow runs in exactly one shard, whatever the times name', () => {
  const files = Array.from({ length: 113 }, (_, i) => `f${i}`)
  const seconds = Object.fromEntries(files.slice(0, 90).map((file, i) => [file, 1 + (i * 37) % 400]))
  const shards = split(flows(...files), 5, took({ ...seconds, 'gone.yaml': 900 }))
  assert.equal(shards.length, 5)
  assert.deepEqual(shards.flat().toSorted(), files.toSorted())
})

test('the same times give the same shards, in whatever order the flows come', () => {
  const runs = took({ a: 30, b: 30, c: 30, d: 10, e: 10 })
  assert.deepEqual(split(flows('a', 'b', 'c', 'd', 'e'), 3, runs), split(flows('e', 'c', 'a', 'd', 'b'), 3, runs))
})

test('one slow run moves no flow: its median over the runs counts', () => {
  const runs = [...took({ a: 20, b: 30, c: 40 }, '1'), ...took({ a: 900, b: 30, c: 40 }, '2'), ...took({ a: 20, b: 30, c: 40 }, '3')]
  assert.deepEqual(split(flows('a', 'b', 'c'), 2, runs), [['c'], ['a', 'b']])
})

test('a flow no run has timed counts as a middling one', () => {
  assert.deepEqual(split(flows('a', 'b', 'c', 'new'), 2, took({ a: 100, b: 40, c: 10 })), [['a'], ['b', 'c', 'new']])
})

test('a flow with a setup script counts the start of Maestro it needs for itself', () => {
  assert.deepEqual(split([...flows('a', 'b', 'c'), { file: 's', setup: 's.mjs' }], 2, took({ a: 80, b: 70, c: 30, s: 25 })), [['c', 's'], ['a', 'b']])
})

test('without times the flows are dealt out in turn', (t) => {
  const file = join(scratch(t), 'times.json')
  const inTurn = [['a', 'd'], ['b', 'e'], ['c']]
  assert.deepEqual(split(flows('a', 'b', 'c', 'd', 'e'), 3, readRuns(file)), inTurn)
  for (const broken of ['', '{', '{}', '{"runs":[{"run":"1"}]}', '{"runs":[{"run":"1","seconds":{"a":"x"}}]}']) {
    writeFileSync(file, broken)
    assert.deepEqual(split(flows('a', 'b', 'c', 'd', 'e'), 3, readRuns(file)), inTurn, broken)
  }
})

test('only a pass tells how long a flow takes, and the last five runs are kept', () => {
  const results = [{ flow: 'a', ok: false, seconds: 900, attempt: 1 }, { flow: 'a', ok: true, seconds: 20, attempt: 2 }, { flow: 'b', ok: false, seconds: 5, attempt: 2 }]
  assert.deepEqual(withRun([], '1', results), took({ a: 20 }))
  assert.deepEqual(withRun([], '1', [{ flow: 'b', ok: false, attempt: 0 }]), [])
  const many = ['1', '2', '3', '4', '5', '6'].reduce((runs, run) => withRun(runs, run, passed({ a: 1 })), [])
  assert.deepEqual(many.map((r) => r.run), ['2', '3', '4', '5', '6'])
})

test("a run whose failed shards ran again is recorded once, with every shard's flows", (t) => {
  const dir = scratch(t)
  const [times, one, two] = ['times.json', 'one.jsonl', 'two.jsonl'].map((name) => join(dir, name))
  const lines = (seconds) => passed(seconds).map((line) => `${JSON.stringify(line)}\n`).join('')
  const record = (...results) => execFileSync(process.execPath, [resolve(import.meta.dirname, 'maestro-times.mjs'), 'record', times, '--run', '7', ...results])
  writeFileSync(one, lines({ a: 10 }))
  record(one)
  writeFileSync(two, lines({ b: 20 }))
  record(one, two)
  assert.deepEqual(JSON.parse(readFileSync(times, 'utf8')), { runs: took({ a: 10, b: 20 }, '7') })
})
