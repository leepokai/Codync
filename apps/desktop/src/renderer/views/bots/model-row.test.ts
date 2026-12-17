import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fieldSummary } from './model-row.ts'

test("a settings row names the permission mode after the model, as the phones' Agent row does", () => {
  assert.equal(fieldSummary('Default · High', 'Approve automatically'), 'Default · High · Approve automatically')
  assert.equal(fieldSummary('Default', 'Ask me'), 'Default · Ask me')
})

test('a row that sets no permissions (a fallback) names only what runs', () => {
  assert.equal(fieldSummary('Default · High'), 'Default · High')
  assert.equal(fieldSummary('Default', null), 'Default')
})
