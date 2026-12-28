#!/usr/bin/env node
// How long each Maestro flow takes on CI's phones, and the split of the suite into shards that end together
// (docs/guides/test-stack/ci-jobs.md#phone-shards-that-end-together). Nobody edits the times: each run outside a pull request records
// its own, and tools/ci-burn-in.mjs splits the next run by them.
//
//   node tools/maestro-times.mjs record <times.json> --run <id> <results.jsonl>…
//
// adds one run's flows to the file, from the results tools/maestro-run.mjs wrote, and keeps the last few runs.
import { existsSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

/** How many runs the file keeps: a flow counts with their median, so one slow machine doesn't move it. */
const KEPT = 5
/** What a flow with a setup script takes besides itself, in seconds: Maestro starts once more, for it alone. */
const OWN_START = 60

const median = (values) => values.toSorted((a, b) => a - b)[Math.floor((values.length - 1) / 2)]

/** The runs recorded in `file`, newest last: [{run, seconds: {flow: s}}]. None when it is missing or isn't one of ours. */
export function readRuns(file) {
  if (!file || !existsSync(file)) return []
  try {
    const { runs } = JSON.parse(readFileSync(file, 'utf8'))
    return runs.filter(({ run, seconds }) => typeof run === 'string' && Object.values(seconds).every((s) => s > 0))
  } catch (error) {
    // The suite still runs whole, split in turn.
    console.error(`${file} has no flow times: ${error.message}`)
    return []
  }
}

/** `runs` with one more, or with the same run again (its failed shards were run again); the last few. */
export function withRun(runs, run, results) {
  // A failed flow stopped early or waited in vain, so only a pass tells how long it takes.
  const seconds = Object.fromEntries(results.filter((r) => r.ok && r.seconds > 0).map((r) => [r.flow, r.seconds]))
  const others = runs.filter((r) => r.run !== run)
  return Object.keys(seconds).length ? [...others, { run, seconds }].slice(-KEPT) : others
}

/**
 * What each of `flows` ([{file, setup}]) takes, in seconds: [{file, seconds}]. One no run has timed counts as a middling
 * one; with no times at all each counts as 1.
 */
export function weighed(flows, runs) {
  const timed = new Map(flows.map(({ file }) => [file, runs.map((r) => r.seconds[file]).filter(Boolean)]))
  const known = [...timed.values()].filter((s) => s.length).map(median)
  const unknown = known.length ? median(known) : 1
  return flows.map(({ file, setup }) => ({ file, seconds: (timed.get(file).length ? median(timed.get(file)) : unknown) + (known.length && setup ? OWN_START : 0) }))
}

/**
 * `flows` in `count` shards, each a list of files: the longest first, each to the shard with the least so far; with no
 * times at all, they are dealt out in turn.
 */
export function split(flows, count, runs) {
  const byName = (a, b) => (a < b ? -1 : 1)
  const shards = Array.from({ length: count }, () => ({ files: [], seconds: 0 }))
  for (const { file, seconds } of weighed(flows, runs).toSorted((a, b) => b.seconds - a.seconds || byName(a.file, b.file))) {
    const least = shards.reduce((a, b) => (b.seconds < a.seconds ? b : a))
    least.files.push(file)
    least.seconds += seconds
  }
  return shards.map(({ files }) => files.toSorted(byName))
}

function main() {
  const { values, positionals: [command, file, ...results] } = parseArgs({ allowPositionals: true, options: { run: { type: 'string' } } })
  if (command !== 'record' || !file || !values.run) throw new Error('Usage: node tools/maestro-times.mjs record <times.json> --run <id> <results.jsonl>…')
  const lines = results.flatMap((f) => readFileSync(f, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)))
  const runs = withRun(readRuns(file), values.run, lines)
  writeFileSync(file, `${JSON.stringify({ runs })}\n`)
  console.log(`${file}: ${runs.length} runs, ${Object.keys(runs.at(-1)?.seconds ?? {}).length} flows in the last`)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
