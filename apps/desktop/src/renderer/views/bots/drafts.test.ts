import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Bot, BotDraft } from '@shared/models'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
}, load(url, context, nextLoad) {
  if (url.endsWith('.ts')) return { format: 'module', shortCircuit: true, source: ts.transpileModule(readFileSync(new URL(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText }
  return nextLoad(url, context)
} })

// theme.ts reads the window's color scheme on load.
Object.assign(globalThis, { window: { matchMedia: () => ({ matches: false, addEventListener: () => {} }) } })

const { normalized } = await import('./drafts.ts')
const { draftOf } = await import('@shared/models')

const cmd = '/opt/hermes -p work acp'
const hermes = { id: 'b1', name: 'Hermes', description: '', avatarColor: 'blue', avatarShape: 'circle', backend: 'hermes', command: cmd, cwd: '', mode: 'default' } as Bot
const draft = (rest: Partial<BotDraft> = {}): BotDraft => ({ ...draftOf(hermes), ...rest })

// #786: a save that keeps the bot's built-in agent keeps its own command.
test("a save on the bot's own built-in agent keeps its own command", () => {
  assert.equal(normalized(draft(), hermes).command, cmd)
})

test('a command typed under Custom is dropped when the bot\'s own agent is picked again', () => {
  assert.equal(normalized(draft({ command: 'my-agent --acp' }), hermes).command, cmd)
  assert.equal(normalized(draft({ command: 'my-agent --acp' }), { ...hermes, command: null }).command, null)
})

test('another built-in agent drops the old one\'s command', () => {
  assert.equal(normalized(draft({ backend: 'claude' }), hermes).command, null)
  assert.equal(normalized(draft(), undefined).command, null, 'a new bot')
})

test('a custom agent keeps its command', () => {
  assert.equal(normalized(draft({ backend: 'custom', command: 'x' }), hermes).command, 'x')
})
