// The design's values as lints (design-values.mjs), run with the app's own configs: what the stylesheets and the views
// may not write, the token each finding names, and what `npm run lint:css -- --fix` writes.
import assert from 'node:assert/strict'
import test from 'node:test'
import { ESLint } from 'eslint'
import stylelint from 'stylelint'

const css = (code, { file = 'views/probe.css', fix = false } = {}) => stylelint.lint({ code, codeFilename: `src/renderer/${file}`, fix })
/** What the stylesheet lint says about one declaration. */
const said = async (declaration, file) => (await css(`.probe {\n  ${declaration};\n}\n`, { file })).results[0].warnings.map((w) => w.text)

test('a stylesheet names the token for a value off the scale', async () => {
  for (const [declaration, ...names] of [
    ['padding: 7PX', 'var(--space-6)'],
    ['font-size: 1.37em', 'var(--text-body)'],
    ['border-radius: 16%', 'var(--radius-xs)'],
    ['color: rebeccapurple', 'color of its own'],
    ['padding: 7px', '7px', 'var(--space-6) (6px) or var(--space-8) (8px)'],
    ['margin-top: -9px', '-9px', 'calc(-1 * var(--space-8)) (8px) or calc(-1 * var(--space-10)) (10px)'],
    ['gap: 60px', '60px', 'ends at var(--space-40) (40px)'],
    ['padding: 0.5rem', '0.5rem', 'var(--space-8) (8px)'],
    ['--edge-gap: 13px', '13px', 'var(--space-12) (12px) or var(--space-14) (14px)'],
    ['border-radius: 9px', '9px', 'var(--radius-xs) (6px) or var(--radius-s) (10px)'],
    ['border-top-left-radius: 18px', '18px', 'var(--radius-l) (16px) or var(--radius-xl) (22px)'],
    ['font-size: 15px', '15px', 'var(--text-body) (14px) or var(--text-title3) (16px)'],
    ['font: 600 11px/1.4 var(--mono)', '11px', 'var(--text-caption) (12px)'],
    ['color: #1a2b3c', '#1a2b3c', 'color of its own'],
    ['background: rgba(var(--text-rgb), 0.3)', 'rgba(…)', 'var(--field-strong)'],
    ['box-shadow: 0 1px 2px black', 'black', 'color of its own'],
  ]) {
    const found = await said(declaration)
    assert.equal(found.length, 1, `${declaration}: ${found}`)
    for (const name of names) assert.ok(found[0].includes(name), `${declaration} names ${name}: ${found[0]}`)
  }
})

test('a stylesheet is free where no scale applies', async () => {
  for (const declaration of [
    'padding: 0 var(--space-8)', 'margin: 0 auto', 'margin: calc(-1 * var(--space-8))', 'padding-top: env(safe-area-inset-top)', 'padding: var(--header-solid)',
    'width: 37px', 'min-height: 28px', 'top: 3px', 'border: 1px solid var(--border)', 'transform: translateY(5px)', 'line-height: 19px',
    'border-radius: 50%', 'border-radius: var(--radius-pill)', 'font-size: 1em', 'font: inherit',
    'mask-image: linear-gradient(#000, transparent)', '--drag-mask: linear-gradient(black, transparent)',
    'color: currentColor', 'color: var(--danger)', 'background: transparent', "background: url('#dots')", "content: '#fff'",
  ]) assert.deepEqual(await said(declaration), [], declaration)
})

test('the fix writes a number a token holds, and only that', async () => {
  for (const [from, to] of [
    ['padding: 8px 12px', 'padding: var(--space-8) var(--space-12)'],
    ['margin: -8px 0', 'margin: calc(-1 * var(--space-8)) 0'],
    ['margin-left: calc(100% - 16px)', 'margin-left: calc(100% - var(--space-16))'],
    ['margin-left: calc(50% + -8px)', 'margin-left: calc(50% + -1 * var(--space-8))'],
    ['border-radius: 10px 10px 0 0', 'border-radius: var(--radius-s) var(--radius-s) 0 0'],
    ['font-size: 14px', 'font-size: var(--text-body)'],
    // The token follows the text size by itself: scaled again, it would grow twice.
    ['font-size: calc(13px * var(--scale))', 'font-size: var(--text-callout)'],
    ['font-size: calc(13px * var(--md-scale))', 'font-size: calc(13px * var(--md-scale))'],
    ['padding: 7px 8px', 'padding: 7px var(--space-8)'],
    ['color: #ffffff', 'color: #ffffff'],
  ]) assert.equal((await css(`.probe {\n  ${from};\n}\n`, { fix: true })).code, `.probe {\n  ${to};\n}\n`, from)
})

test('the theme gives the tokens their values and follows them otherwise; the island is exempt', async () => {
  assert.deepEqual(await said('--text: #123456', 'styles\\theme.css'), [])
  assert.deepEqual(await said('--space-8: 9px', 'styles/theme.css'), [])
  assert.deepEqual(await said('--text: #123456', 'styles/theme.css'), [])
  assert.equal((await said('padding: 9px', 'styles/theme.css')).length, 1)
  assert.deepEqual(await said('padding: 9px; color: #000', 'views/island/probe.css'), [])
})

test('an exception in a stylesheet says why and still silences something', async () => {
  const comment = (words) => `.probe {\n  /* stylelint-disable-next-line codync/design-values${words} */\n  `
  const wrong = async (code) => {
    const [result] = (await css(code)).results
    return result.warnings.length
  }
  assert.equal(await wrong(`${comment(' -- a drawn grid')}color: #123456;\n}\n`), 0)
  assert.ok(await wrong(`${comment('')}color: #123456;\n}\n`), 'without a reason')
  assert.ok(await wrong(`${comment(' -- a drawn grid')}color: var(--text);\n}\n`), 'needless')
})

const eslint = new ESLint({ overrideConfig: { languageOptions: { parserOptions: { projectService: false } }, rules: { '@typescript-eslint/no-floating-promises': 'off', 'interface/text': 'off' } } })
/** What the views' lint says about one element. */
async function element(code, file = 'views/Probe.tsx') {
  const [result] = await eslint.lintText(`const probe = ${code}`, { filePath: `src/renderer/${file}` })
  return result.messages.filter((m) => m.ruleId === 'design/values').map((m) => m.message)
}

test('a view names the token for a value off the scale', async () => {
  for (const [code, ...names] of [
    ['<HStack gap={9} />', '9', '8 (8px) or 10 (10px)'],
    ['<VStack gap={wide ? 18 : 8} />', '18', '16 (16px) or 20 (20px)'],
    ['<Spacer min={5} />', '5', '4 (4px) or 6 (6px)'],
    ['<Text size={15} />', '15', 'size="body" (14px) or size="title3" (16px)'],
    ['<div style={{ paddingLeft: depth * 18 }} />', '18', 'var(--space-16) (16px) or var(--space-20) (20px)'],
    ['<div style={{ borderRadius: open ? 9 : 0 }} />', '9', 'var(--radius-xs) (6px) or var(--radius-s) (10px)'],
    ['<div style={{ margin: `${top}px 7px` }} />', '7', 'var(--space-6) (6px) or var(--space-8) (8px)'],
    ['<div style={{ padding: 8 }} />', 'belongs in the view\'s stylesheet, as var(--space-8)'],
    ['<div style={{ color: on ? "#123456" : undefined }} />', '#123456', 'color of its own'],
    ['<Icon name="xmark" color="#fff" />', '#fff', 'color of its own'],
  ]) {
    const found = await element(code)
    assert.equal(found.length, 1, `${code}: ${found}`)
    for (const name of names) assert.ok(found[0].includes(name), `${code} names ${name}: ${found[0]}`)
  }
})

test('a view is free where no scale applies', async () => {
  for (const code of [
    '<HStack gap={8} />', '<HStack gap={0} />', '<Spacer min={12} />', '<Text size="body" />', '<Icon name="xmark" size={15} />',
    '<div style={{ width: 37, top: 3, height: rows * 21 }} />', '<div style={{ paddingLeft: depth * 16 }} />', '<div style={{ borderRadius: size * 0.28 }} />',
    '<div style={{ color: "var(--danger)", background: tint }} />', '<CharacterAvatar color="blue" />', '<Probe data={{ gap: 9, color: "#123456" }} />',
  ]) assert.deepEqual(await element(code), [], code)
  assert.deepEqual(await element('<HStack gap={9} />', 'views/island/Probe.tsx'), [])
})
