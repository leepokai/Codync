import { test, expect } from '@playwright/test'
import { api, attach, withPrefs } from './sandbox.ts'

test('the workflow canvas reads in Italian', async () => {
  const { browser, page } = await attach()
  type Listed = { workflows: { id: string }[] }
  const ids = async () => (await api<Listed>(page, 'workflows', {})).workflows.map((w) => w.id)
  const before = new Set(await ids())
  const restore = await withPrefs(page, { appLanguage: 'it', listHidden: false, workflowChatOpen: true, workflowToolsFolded: false })
  try {
    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await page.locator('.nav-rail [data-page="workflows"]').click()
    await page.locator('.sidebar-header').getByRole('button', { name: 'Nuovo workflow', exact: true }).click()
    await expect(page.locator('.workflow-zoom')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Esegui workflow', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Cronologia', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Ingrandisci', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Rimpicciolisci', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Minimappa', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Invia', exact: true })).toBeVisible()
    await page.getByRole('button', { name: 'Aggiungi trigger', exact: true }).click()
    await expect(page.getByText('Manuale', { exact: true }).first()).toBeVisible()
  } finally {
    await restore().catch(() => {})
    await page.reload().catch(() => {})
    for (const id of await ids().catch(() => [])) if (!before.has(id)) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    await browser.close()
  }
})
