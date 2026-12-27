#!/usr/bin/env node
// Measures every text on a platform's screens, the ones its pictures show, where texts have the least room: long names,
// narrow windows, large text, languages with long words (docs/guides/ui-screenshots.md#text-that-fits):
//
//   node tools/ui-screenshots/text-fit.mjs <desktop|android|ios>
//
// Of this checkout alone, uncommitted changes included. It ends with an error that names each text that runs out of its
// box, lies over something else or is cut without an "…"; a picture of each is in `out/<platform>-text`.
import { rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { interruptible } from './command.mjs'
import { platforms } from './report.mjs'

const platform = process.argv[2]
if (!Object.hasOwn(platforms, platform)) throw new Error('text-fit.mjs needs a platform: desktop, android or ios')
const { measure } = await import(`./${platform}.mjs`)
const out = join(import.meta.dirname, 'out', `${platform}-text`)
rmSync(out, { recursive: true, force: true })
const signal = interruptible()
try {
  await measure(resolve(import.meta.dirname, '../..'), out, { signal })
  console.log(`${platforms[platform]} screens: every text fits`)
} catch (error) {
  // Stopped from outside, it found out nothing.
  if (!signal.aborted) {
    console.error(`${platforms[platform]} screens: ${error.message}. What to do: docs/guides/ui-screenshots.md#text-that-fits. Pictures: ${out}`)
    process.exitCode = 1
  }
}
