import assert from 'node:assert/strict'
import test from 'node:test'
import { ESLint } from 'eslint'

const eslint = new ESLint()
const refused = async (code, filePath) => (await eslint.lintText(code, { filePath }))[0].messages.map((m) => m.message.split(' ')[0])

test('a wait that asks an async function, whose promise already counts as yes, is refused in specs and scripts', async () => {
  for (const file of ['e2e/probe.spec.ts', 'tools/probe.mjs']) {
    assert.deepEqual(await refused('await page.waitForFunction(async () => (await state()).ready)\n', file), ['waitForFunction'], file)
    assert.deepEqual(await refused("await page.waitForFunction(async function () { return ready() }, undefined, { timeout: 1 })\n", file), ['waitForFunction'], file)
    assert.deepEqual(await refused('await page.waitForFunction(() => window.ready)\n', file), [], file)
  }
})
