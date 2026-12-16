import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import { attach } from './sandbox.ts'

const fixturePath = resolve(__dirname, 'model-picker-provider-fixture.tsx').replace(/\\/g, '/')
const fixture = fixturePath.startsWith('/') ? `/@fs${fixturePath}` : `/@fs/${fixturePath}`

test('model picker keeps long provider prefixes from hiding OpenCode model names', async () => {
  const { browser, page } = await attach()
  const previousLanguage = await page.evaluate(() => localStorage.getItem('appLanguage'))
  try {
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('en')))
    await page.reload()
    await page.evaluate(async (path) => {
      const { mount } = (await import(path)) as typeof import('./model-picker-provider-fixture.tsx')
      const handle = mount()
      ;(window as unknown as { __providerPickerHandle: typeof handle }).__providerPickerHandle = handle
    }, fixture)

    const root = page.locator('.e2e-model-picker-provider')
    const field = root.locator('.model-picker-field').first()
    await expect(field).toContainText('DeepSeek V3.2 · Synthetic')
    await expect(field).toHaveAttribute('title', 'OpenCode · Synthetic / DeepSeek V3.2')

    await field.click()
    const panel = page.locator('.model-picker[data-open]')
    const list = panel.locator('.model-picker-list')
    await expect(panel).toBeVisible()
    const panelBox = await panel.boundingBox()
    expect(panelBox?.width).toBeGreaterThanOrEqual(418)

    // Each row separates the model name from its provider prefix and keeps the full label in its hover tooltip.
    for (const [modelName, provider, full] of [
      ['GPT-5.4', 'CommandCode', 'CommandCode / GPT-5.4'],
      ['GPT-5.3-Codex', 'CommandCode', 'CommandCode / GPT-5.3-Codex'],
      ['Claude Sonnet 4.6', 'OpenDesign Cloud', 'OpenDesign Cloud / Claude Sonnet 4.6'],
      ['Gemini 3.1 Pro', 'OpenDesign Cloud', 'OpenDesign Cloud / Gemini 3.1 Pro'],
    ]) {
      const row = list.locator('.model-picker-row', { hasText: modelName }).filter({ hasText: provider }).first()
      await expect(row).toBeVisible()
      await expect(row).toHaveAttribute('title', full)
      const overflows = await row.locator('.model-picker-label > .truncate').evaluateAll((els) =>
        els.some((el) => el.scrollWidth > el.clientWidth + 1),
      )
      expect(overflows, `${full} primary/provider labels should fit without truncation`).toBe(false)
    }

    // Searching still matches both provider prefixes and model names.
    const matching = list.locator('.model-picker-row').filter({ hasNotText: 'Model ID' })
    const search = panel.getByRole('textbox', { name: 'Search models' })
    await search.fill('OpenDesign Cloud')
    await expect(matching).toHaveCount(2)
    await expect(list).toContainText('Claude Sonnet 4.6')
    await expect(list).toContainText('Gemini 3.1 Pro')

    await search.fill('GPT-5.3-Codex')
    await expect(matching).toHaveCount(2)
    await matching.filter({ hasText: 'OpenCode Go' }).click()

    await expect(field).toContainText('GPT-5.3-Codex · OpenCode Go')
    await expect(field).toHaveAttribute('title', 'OpenCode · OpenCode Go / GPT-5.3-Codex')
    await expect.poll(() =>
      page.evaluate(() => (window as unknown as { __providerPickerHandle: { savedModel: () => string | null } }).__providerPickerHandle.savedModel()),
    ).toBe('opencode-go/gpt-5.3-codex')
  } finally {
    await page
      .evaluate((previous) => {
        ;(window as unknown as { __providerPickerHandle?: { unmount: () => void } }).__providerPickerHandle?.unmount()
        if (previous === null) localStorage.removeItem('appLanguage')
        else localStorage.setItem('appLanguage', previous)
      }, previousLanguage)
      .catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})
