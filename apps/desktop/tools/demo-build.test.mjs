import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join, matchesGlob, relative } from 'node:path'
import { parse } from 'yaml'
import demo from '../vite.demo.config.ts'

const app = join(import.meta.dirname, '..')

test('the build the UI screenshots are drawn from never ends up in the packaged app', () => {
  const { files } = parse(readFileSync(join(app, 'electron-builder.yml'), 'utf8'))
  const page = relative(app, join(demo({ command: 'build', mode: 'screenshots' }).build.outDir, 'index.html'))
  assert.deepEqual(files.filter((packed) => matchesGlob(page, packed)), [], `${page} is packed`)
})
