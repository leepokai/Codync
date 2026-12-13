import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { agentPaint, agentSolid, isAgentPicture, pictures } from './agent-brands.ts'

test('a solid brand paints its color, on CSS and on a canvas', () => {
  assert.equal(agentPaint('claude-acp'), '#D97757')
  assert.equal(agentSolid('claude-acp', true), '#D97757')
})

test('a gradient brand paints its gradient in CSS and its middle color on a canvas', () => {
  assert.equal(agentPaint('gemini'), 'linear-gradient(to top right, #4796E3, #9178C7, #C96673)')
  assert.equal(agentSolid('gemini', false), '#9178C7')
})

test('a black mark or an unknown agent is ink', () => {
  for (const registry of ['codex-acp', null, undefined]) {
    assert.equal(agentPaint(registry), 'var(--text)')
    assert.equal(agentSolid(registry, false), '#000000')
    assert.equal(agentSolid(registry, true), '#FFFFFF')
  }
})

test('the pictures are the logos with a fill of their own, as Android generates them', () => {
  const folder = new URL('../assets/agents/', import.meta.url)
  const files = readdirSync(folder)
  for (const registry of pictures) assert.ok(files.includes(`${registry}.svg`), `${registry} is a picture with no logo`)
  for (const file of files) {
    // The shapes `keeps_its_colors` reads: paths and square-cornered rects.
    const shapes = [...readFileSync(new URL(file, folder), 'utf8').matchAll(/<(?:path|rect)\b[^>]*>/g)].map(([shape]) => shape).filter((shape) => !/\br[xy]=/.test(shape))
    const fills = shapes.flatMap((shape) => [.../\bfill="(#[0-9A-Fa-f]{3,6})"/.exec(shape)?.slice(1) ?? []]).map((fill) => fill.toUpperCase())
    const ownColors = fills.some((fill) => !['#000', '#000000', '#FFF', '#FFFFFF'].includes(fill))
    assert.equal(isAgentPicture(file.replace('.svg', '')), ownColors, file)
  }
})
