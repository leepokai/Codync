import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import type { AgentModels } from '../src/shared/agent-models'
import { attach } from './sandbox'

const path = resolve(__dirname, 'agent-models-fixture.tsx').replace(/\\/g, '/')
const fixture = path.startsWith('/') ? `/@fs${path}` : `/@fs/${path}`

// The host's corrected Pi catalog: reasoning stays with the model; permissions are Codync's own modes.
const catalog: AgentModels = {
  models: [{ id: 'test-model', name: 'Test model', options: [{
    id: 'thought_level', name: 'Thinking', kind: 'reasoning', default: 'high',
    values: ['low', 'medium', 'high', 'xhigh', 'max'].map((id) => ({ id, name: `Thinking: ${id}` })),
  }] }],
  currentModelId: 'test-model', defaultModelOptions: true,
  modes: [{ id: 'ask', name: 'Ask me' }, { id: 'approveAll', name: 'Approve automatically' }],
}

type Handle = { unmount: () => void; savedMode: () => string | null; saveCount: () => number }

for (const mode of ['auto', 'approveAll']) {
  for (const available of [true, false]) {
    test(`Pi permissions preserve ${mode} with a ${available ? 'loaded' : 'failed'} catalog`, async () => {
      const { browser, page } = await attach()
      const previousLanguage = await page.evaluate(() => localStorage.getItem('appLanguage'))
      try {
        await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('en')))
        await page.reload()
        await page.evaluate(async ({ fixture, mode, catalog }) => {
          const { mount } = await import(fixture) as typeof import('./agent-models-fixture')
          ;(window as unknown as { __piPermissions: Handle }).__piPermissions = mount({ mode, catalog })
        }, { fixture, mode, catalog: available ? catalog : null })
        const root = page.locator('.e2e-agent-models')
        await root.locator('.model-picker-field').first().click()
        const panel = page.locator('.model-picker')
        const control = panel.locator('.model-picker-permissions')
        await expect(control).toContainText(mode === 'approveAll' ? 'Approve automatically' : available ? 'Ask me' : 'Auto')
        if (available) {
          await expect(panel.getByRole('radiogroup', { name: 'Thinking' })).toBeVisible()
          await expect(panel.getByRole('radio', { name: 'Thinking: high', exact: true })).toHaveAttribute('aria-checked', 'true')
        } else {
          await expect(panel).toContainText('Model list unavailable')
        }
        await control.click()
        const items = page.getByRole('menuitemradio')
        await expect(items).toHaveCount(available ? 2 : 1)
        await expect(items.filter({ hasText: 'Thinking:' })).toHaveCount(0)
        await test.info().attach('Pi permission choices', { body: await page.screenshot(), contentType: 'image/png' })
        if (available) {
          const next = mode === 'approveAll' ? 'Ask me' : 'Approve automatically'
          await page.getByRole('menuitemradio', { name: new RegExp(`^${next}`) }).click()
          await expect(control).toContainText(next)
          await expect.poll(() => page.evaluate(() => (window as unknown as { __piPermissions: Handle }).__piPermissions.savedMode()))
            .toBe(mode === 'approveAll' ? 'ask' : 'approveAll')
        } else {
          // Even clicking the preserved, unlisted value must not rewrite the bot on a failed list.
          await items.click()
          await expect(page.getByRole('menu')).toHaveCount(0)
          await expect(control).toContainText(mode === 'approveAll' ? 'Approve automatically' : 'Auto')
          expect(await page.evaluate(() => (window as unknown as { __piPermissions: Handle }).__piPermissions.saveCount())).toBe(0)
        }
      } finally {
        await page.evaluate((previous) => {
          ;(window as unknown as { __piPermissions?: Handle }).__piPermissions?.unmount()
          if (previous === null) localStorage.removeItem('appLanguage')
          else localStorage.setItem('appLanguage', previous)
        }, previousLanguage).catch(() => {})
        await page.reload().catch(() => {})
        await browser.close()
      }
    })
  }
}
