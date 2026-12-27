import assert from 'node:assert/strict'
import test from 'node:test'
import { ESLint } from 'eslint'

const eslint = new ESLint({ overrideConfig: { languageOptions: { parserOptions: { projectService: false } }, rules: { '@typescript-eslint/no-floating-promises': 'off', 'interface/text': 'off' } } })
async function lint(source, folder = 'views', file = 'Probe.tsx') {
  const [result] = await eslint.lintText(source, { filePath: 'src/renderer/' + folder + '/' + file })
  return result.messages.map(m => m.ruleId)
}

test('views and shared controls use Base UI through the design system', async () => {
  for (const folder of ['components', 'views']) {
    for (const code of ['<button />', "const props = { role: 'button' }; <div {...props} />", '<div role="menu" />', '<div role="listbox" />', "import { createElement as h } from 'react'; h('input')", '<textarea />', '<input />', '<form />', '<fieldset />', '<div role="radio" />', '<Foo render={<button />} />', "React.createElement('button')", '<div className="card tw:flex" />', '<div className={`tw:bg-${tone}`} />']) {
      assert.deepEqual(await lint(code, folder), ['codync/renderer-controls'], code)
    }
    assert.deepEqual(await lint('<Action className={active ? "shown" : "hidden"} />', folder), [])
  }
  const slot = "import { Radio as R } from '@base-ui/react/radio'; const row = <R.Root nativeButton render={<button />} />"
  assert.deepEqual(await lint(slot, 'components'), [])
  assert.ok((await lint(slot)).includes('no-restricted-imports'))
  assert.deepEqual(await lint("import('@base-ui/react/button')"), ['codync/renderer-controls'])
  assert.deepEqual(await lint("require('@base-ui/react')"), ['codync/renderer-controls'])
  assert.deepEqual(await lint(slot.replace('<button />', '<button onClick={pick} />'), 'components'), ['codync/renderer-controls'])
})

test('only the page frame places the edges content fades out under', async () => {
  for (const code of ['<div className="scroll-edge top" />', '<div className="card-form scroll-edges" />', '<div className={`${name} scroll-edges`} />', "<div className={flush ? 'list' : 'list scroll-edges'} />"]) {
    for (const folder of ['components', 'views']) assert.deepEqual(await lint(code, folder), ['codync/renderer-controls'], code)
    assert.deepEqual(await lint(code, 'components', 'PageFrame.tsx'), [], code)
  }
  assert.deepEqual(await lint('<ScrollPage className="list" />'), [])
})
