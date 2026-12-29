import { test, expect } from '@playwright/test'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { basename, join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

test('linking and moving back keep one workflow and require confirmation', async () => {
  const { browser, page } = await attach()
  // The host shows the folder's full path; only the native call expands a Windows short name (RUNNER~1).
  const project = realpathSync.native(mkdtempSync(join(tmpdir(), 'workflow-project-')))
  const title = basename(project)
  let botId = ''
  let id = ''
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: title, backend: 'custom', command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/mode_agent.py')),
      projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const created = await api<{ workflow: { id: string } }>(page, 'createWorkflow', { title })
    id = created.workflow.id
    const file = join(project, '.codync', 'workflows', id + '.js')
    await page.locator('.nav-rail [data-page="workflows"]').click()
    const row = page.locator('aside.sidebar button.thread-row').filter({ hasText: title })
    await expect(row).toContainText('This computer')
    await row.click()
    const trigger = page.locator('.workflow-title-wrap .workflow-location')
    await trigger.click()
    await page.getByText(project, { exact: true }).click()
    await expect(page.getByText('Only this file moves. Codync won’t commit it to Git.')).toBeVisible()
    await expect(page.getByText(file, { exact: true })).toBeVisible()
    expect(existsSync(file)).toBe(false)
    const move = page.getByRole('button', { name: 'Move workflow', exact: true })
    await move.click()
    await expect(trigger).toHaveText(title)
    expect(readFileSync(file, 'utf8')).toContain('export const meta')
    await trigger.click()
    await expect(page.getByRole('alertdialog').filter({ hasText: 'Move back to this computer' }).getByText(file, { exact: true })).toBeVisible()
    await page.getByRole('button', { name: 'Move back to this computer' }).click()
    await move.click()
    await expect(row).toContainText('This computer')
    expect(existsSync(file)).toBe(false)
    expect(existsSync(join(project, '.git'))).toBe(false)
  } finally {
    if (id) await api(page, 'deleteWorkflow', { id })
    if (botId) await api(page, 'deleteBot', { botId })
    await browser.close()
    rmSync(project, { recursive: true, force: true })
  }
})

test('reviewing a project script checks the selected file again before it is added', async () => {
  const { browser, page } = await attach()
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'workflow-files-')))
  const title = basename(root)
  const file = join(root, '.codync', 'workflows', 'review.js')
  const other = join(root, '.claude', 'workflows', 'review.js')
  const script = `export const meta = {name: "${title}"}\nreturn "first"`
  const changed = script.replace('first', 'second')
  let botId = ''
  const listed = async () => (await api<{ workflows: { id: string; title: string }[] }>(page, 'workflows', {})).workflows.find(w => w.title === title)
  try {
    for (const folder of ['.codync', '.claude']) mkdirSync(join(root, folder, 'workflows'), { recursive: true })
    writeFileSync(file, script)
    writeFileSync(other, script.replace(title, 'Other workflow'))
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: title, backend: 'custom', command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/mode_agent.py')),
      projects: [root], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.nav-rail [data-page="workflows"]').click()
    const dialog = page.locator('.workflow-review')
    const open = async () => {
      await page.locator('aside.sidebar').getByRole('button', { name: 'Files', exact: true }).click({ timeout: 10000 })
      await expect(dialog.getByText(other, { exact: true })).toBeVisible()
      await dialog.getByText(file, { exact: true }).click({ timeout: 10000 })
    }
    await open()
    await expect(dialog.getByLabel('Script')).toHaveValue(script)
    writeFileSync(file, changed)
    await dialog.getByRole('button', { name: 'Approve' }).click()
    await expect(dialog.getByText('This workflow was edited somewhere else')).toBeVisible()
    expect(await listed()).toBeUndefined()
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await open()
    await expect(dialog.getByLabel('Script')).toHaveValue(changed)
    await dialog.getByRole('button', { name: 'Approve' }).click()
    await expect(dialog).toHaveCount(0)
    await expect.poll(listed).toBeDefined()
    await expect(page.locator('aside.sidebar button.thread-row', { hasText: title })).toHaveCount(1)
    expect(readFileSync(file, 'utf8')).toBe(changed)
  } finally {
    const workflow = await listed()
    if (workflow) await api(page, 'deleteWorkflow', { id: workflow.id })
    if (botId) await api(page, 'deleteBot', { botId })
    await browser.close()
    rmSync(root, { recursive: true, force: true })
  }
})
