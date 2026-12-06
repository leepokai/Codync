import assert from 'node:assert/strict'
import { test } from 'node:test'
import { agentPaint, agentSolid } from './agent-brands.ts'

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
