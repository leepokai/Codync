// The lints for text that stays inside its box (text-fit.mjs), run with the app's own configs.
import assert from 'node:assert/strict'
import test from 'node:test'
import { ESLint } from 'eslint'
import stylelint from 'stylelint'

/** What the lint says about one rule's declarations. */
async function said(declarations, file = 'views/probe.css') {
  const { results } = await stylelint.lint({ code: `.probe {\n  ${declarations};\n}\n`, codeFilename: `src/renderer/${file}` })
  return results[0].warnings.filter((w) => w.rule === 'codync/text-fit').map((w) => w.text)
}

test('a stylesheet keeps no text on its line by itself, and is told what does', async () => {
  for (const [declarations, name] of [
    ['white-space: nowrap', '<Text truncate>'], ['text-wrap: nowrap', '<Text truncate>'], ['text-wrap-mode: NOWRAP', '<Text truncate>'],
    ['overflow: hidden; text-overflow: ellipsis', '<Text truncate>'],
    ['-webkit-line-clamp: 3', '<Text lines={…}>'], ['line-clamp: 1', '<Text lines={…}>'],
    ['white-space: pre', '`pre-wrap`'],
  ]) {
    const found = await said(declarations)
    assert.equal(found.length, 1, `${declarations}: ${found}`)
    assert.ok(found[0].includes(name), `${declarations} names ${name}: ${found[0]}`)
    assert.equal((await said(declarations, 'views/island/probe.css')).length, 1, 'the island is no exception')
  }
})

test('text that wraps or scrolls is free, and so is the theme, where the classes are written', async () => {
  for (const declarations of ['white-space: pre-wrap', 'white-space: normal', 'white-space: pre; overflow-x: auto', '--lines: 3', 'text-wrap: balance', 'flex-wrap: nowrap']) {
    assert.deepEqual(await said(declarations), [], declarations)
  }
  assert.deepEqual(await said('white-space: nowrap; text-overflow: ellipsis', 'styles/theme.css'), [])
})

test('an inline style keeps no text on its line either', async () => {
  const eslint = new ESLint({ overrideConfig: { languageOptions: { parserOptions: { projectService: false } }, rules: { '@typescript-eslint/no-floating-promises': 'off', 'interface/text': 'off' } } })
  const found = async (style) => {
    const [result] = await eslint.lintText(`export const Probe = ({ on, lines }: { on: boolean; lines: number }) => <span style={{ ${style} }}>{on ? lines : null}</span>\n`, { filePath: 'src/renderer/views/probe.tsx' })
    return result.messages.filter((m) => m.ruleId === 'layout/text-fit').map((m) => m.message)
  }
  for (const [style, name] of [
    ["whiteSpace: 'nowrap'", '<Text truncate>'], ["whiteSpace: on ? 'nowrap' : undefined", '<Text truncate>'], ["textOverflow: 'ellipsis'", '<Text truncate>'],
    ['WebkitLineClamp: lines', '<Text lines={…}>'], ["whiteSpace: 'pre'", '`pre-wrap`'],
  ]) {
    const messages = await found(style)
    assert.equal(messages.length, 1, `${style}: ${messages}`)
    assert.ok(messages[0].includes(name), `${style} names ${name}: ${messages[0]}`)
  }
  for (const style of ["whiteSpace: 'pre-wrap'", "whiteSpace: 'pre', overflowX: 'auto'", "flexWrap: 'nowrap'"]) assert.deepEqual(await found(style), [], style)
})
