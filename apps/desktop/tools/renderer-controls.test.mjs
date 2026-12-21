import assert from 'node:assert/strict'
import test from 'node:test'
import { ESLint } from 'eslint'

const eslint = new ESLint({ overrideConfig: { languageOptions: { parserOptions: { projectService: false } }, rules: { '@typescript-eslint/no-floating-promises': 'off' } } })
async function lint(source, folder = 'views') {
  const [result] = await eslint.lintText(source, { filePath: 'src/renderer/' + folder + '/Probe.tsx' })
  return result.messages.map(m => m.ruleId)
}

test('views and shared controls use Base UI through the design system', async () => {
  for (const folder of ['components', 'views']) {
    for (const code of ['<button />', '<div role="menu" />', '<div role="listbox" />', "import { createElement as h } from 'react'; h('input')", '<textarea />', '<input />', '<form />', '<fieldset />', '<div role="radio" />', '<Foo render={<button />} />', "React.createElement('button')", '<div className={`tw:bg-${tone}`} />']) {
      assert.deepEqual(await lint(code, folder), ['codync/renderer-controls'], code)
    }
    assert.deepEqual(await lint('<Action className={active ? "tw:flex" : "tw:hidden"} />', folder), [])
  }
  const slot = "import { Radio as R } from '@base-ui/react/radio'; const row = <R.Root nativeButton render={<button />} />"
  assert.deepEqual(await lint(slot, 'components'), [])
  assert.ok((await lint(slot)).includes('no-restricted-imports'))
  assert.deepEqual(await lint("import('@base-ui/react/button')"), ['codync/renderer-controls'])
  assert.deepEqual(await lint("require('@base-ui/react')"), ['codync/renderer-controls'])
  assert.deepEqual(await lint(slot.replace('<button />', '<div role="menu" />', '<div role="listbox" />', "import { createElement as h } from 'react'; h('input')",  '<button onClick={pick} />'), 'components'), ['codync/renderer-controls'])
})

test('component styles stay in Tailwind while platform drag regions and theme variables remain CSS', async () => {
  const lintCss = async source => {
    const [result] = await new ESLint().lintText(source, { filePath: 'src/renderer/views/probe.css' })
    return result.messages.map(m => m.ruleId)
  }
  for (const code of ['.card { display: flex }', '.card:hover { @apply flex; }', '@import "./legacy.css";']) {
    assert.deepEqual(await lintCss(code), ['codync/renderer-styles'], code)
  }
  assert.deepEqual(await lintCss('.chrome { -webkit-app-region: drag; --edge: 2px }'), [])
})
