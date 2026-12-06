// Bot Manager's pause echo: a host that leaves `paused` out did not apply the pause.
import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
}, load(url, context, nextLoad) {
  if (url.endsWith('.ts')) return { format: 'module', shortCircuit: true, source: ts.transpileModule(readFileSync(new URL(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText }
  return nextLoad(url, context)
} })

const { pauseEcho } = await import('@shared/old-host')

test("an older host's updateBot that omits paused did not pause the bot", () => {
  // Success with the field left out: the host ignored it. Missing reads as not paused, and it is not an applied pause.
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', name: 'Bot' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', name: 'Bot' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: false } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: true } }), { applied: true, paused: true })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', paused: false } }), { applied: true, paused: false })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', paused: true } }), { applied: false, paused: true })
  assert.deepEqual(pauseEcho(true, {}), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: 'yes' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, null), { applied: false, paused: false })
})
