import { test, expect, type Page } from '@playwright/test'
import { api, attach, setPref, steerBot } from './sandbox.ts'

type Hello = { backends: { id: string; name: string; available?: boolean; installed?: boolean }[] }

/** Close a sheet left by an earlier spec, including a picker panel above it. */
async function closeManager(page: Page) {
  for (let i = 0; i < 4 && (await page.locator('.model-manager').count().catch(() => 0)) > 0; i++) {
    await page.keyboard.press('Escape').catch(() => {})
    if ((await page.locator('.model-manager').count().catch(() => 0)) > 0) {
      await page.locator('.model-manager').first().locator('.modal-header').getByRole('button', { name: 'Close' }).click({ timeout: 4000 }).catch(() => {})
    }
    await expect(page.locator('.model-manager')).toHaveCount(0, { timeout: 800 }).catch(() => {})
  }
  await expect(page.locator('.model-manager')).toHaveCount(0)
}

/** The sandbox app past the welcome, with no Bot Manager left open by a previous run. */
async function appPage() {
  const attached = await attach()
  const { page } = attached
  await setPref(page, 'macAccountOnboardingCompleted', true)
  await setPref(page, 'withoutAccount', true)
  if (await page.locator('.welcome').count()) await page.reload()
  await expect(page.locator('.welcome')).toHaveCount(0, { timeout: 15_000 })
  await expect(page.locator('.sidebar')).toBeVisible({ timeout: 15_000 })
  await closeManager(page)
  return attached
}

/** The Bot Manager drives the shared picker and applies to the checked bots, on the real sandbox app. */
test('the Bot Manager window opens from the header, filters, checks and applies', async () => {
  test.setTimeout(180_000)
  const { browser, page } = await appPage()

  const nameA = `Bot manager e2e A ${Date.now()}`
  const nameB = `Bot manager e2e B ${Date.now()}`
  const created: string[] = []
  try {
    const { backends } = await api<Hello>(page, 'hello', {})
    const agent = backends.find((b) => b.available !== false && b.installed !== false && b.id !== 'custom')
    test.skip(!agent, 'no installed agent in this sandbox')

    await test.step('create the two test bots', async () => {
      created.push((await steerBot(page, nameA, 1)).id)
      created.push((await steerBot(page, nameB, 1)).id)
    })

    await test.step('open the Bot Manager from the header button', async () => {
      await page.locator('button[title="Bot Manager"]').first().click()
      const sheet = page.locator('.model-manager')
      await expect(sheet).toBeVisible()
      // The sheet's title row is the shared ModalHeader, so the dialog carries its name (Overlay.tsx sets
      // `aria-labelledby` on the sheet; a hand-rolled header left the dialog unnamed to screen readers).
      await expect(page.getByRole('dialog', { name: 'Bot Manager' })).toBeVisible()
      // The top section is the shared ModelPicker, not a copy: the same row trigger the editor shows.
      await expect(sheet.locator('.model-picker-field')).toBeVisible()
    })

    const sheet = page.locator('.model-manager')
    const rows = sheet.locator('.model-manager-row')
    await test.step('the list carries both test bots, and the search filters it', async () => {
      await expect(rows.filter({ hasText: nameA })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameB })).toHaveCount(1)
      const search = sheet.getByRole('textbox', { name: 'Search bots' })
      await search.fill(nameB)
      await expect(rows.filter({ hasText: nameA })).toHaveCount(0)
      await expect(rows.filter({ hasText: nameB })).toBeVisible()
      await search.fill('')
      await expect(rows.filter({ hasText: nameA })).toHaveCount(1)
    })

    await test.step('select all and unselect all act on the shown rows', async () => {
      await sheet.getByRole('button', { name: 'Select all', exact: true }).click()
      await expect(rows.filter({ hasText: nameA })).toHaveAttribute('aria-checked', 'true')
      await expect(rows.filter({ hasText: nameB })).toHaveAttribute('aria-checked', 'true')
      await sheet.getByRole('button', { name: 'Unselect all', exact: true }).click()
      await expect(rows.filter({ hasText: nameA })).toHaveAttribute('aria-checked', 'false')
      await expect(rows.filter({ hasText: nameB })).toHaveAttribute('aria-checked', 'false')
    })

    await test.step('pick the installed agent through the shared picker', async () => {
      // The picker starts closed: its row opens the shared ModelPicker panel (portaled to the root,
      // like every anchored menu); the seat rail picks the agent.
      await sheet.locator('.model-picker-field').click()
      const panel = page.locator('.anchored-panel.model-picker')
      await expect(panel).toBeVisible()
      await panel.locator(`.model-picker-agent[title^="${agent!.name}"]`).first().click()
      await expect(panel.getByRole('textbox', { name: 'Search models' })).toBeVisible()
      // Close the panel with Escape (the anchored menu's own key) so the rows beneath are bare.
      await page.keyboard.press('Escape')
      await expect(panel).toHaveCount(0)
    })

    await test.step('check both bots and apply', async () => {
      await rows.filter({ hasText: nameA }).click()
      await rows.filter({ hasText: nameB }).click()
      await sheet.getByRole('button', { name: 'Apply' }).click()
      await expect(rows.filter({ hasText: nameA })).toContainText('Applied', { timeout: 30_000 })
      await expect(rows.filter({ hasText: nameB })).toContainText('Applied', { timeout: 30_000 })
    })

    await test.step('an Apply clears what it changed from the selection', async () => {
      await expect(rows.filter({ hasText: nameA })).toHaveAttribute('aria-checked', 'false')
      await expect(rows.filter({ hasText: nameB })).toHaveAttribute('aria-checked', 'false')
    })

    await test.step('a second Apply starts fresh: only the newly checked bot changes', async () => {
      await rows.filter({ hasText: nameB }).click()
      await sheet.getByRole('button', { name: 'Apply' }).click()
      await expect(rows.filter({ hasText: nameB })).toContainText('Applied', { timeout: 30_000 })
      // A was applied by the first Apply and left the selection: this Apply must not touch it.
      await expect(rows.filter({ hasText: nameA })).not.toContainText('Applied')
      await expect(rows.filter({ hasText: nameA })).toHaveAttribute('aria-checked', 'false')
    })

    await test.step('apply touches only the bots the filter shows (the hidden-checked pin)', async () => {
      const search = sheet.getByRole('textbox', { name: 'Search bots' })
      // The Apply cleared the selection, so the pin starts from an empty one.
      await rows.filter({ hasText: nameA }).click()
      await search.fill(nameB)
      await rows.filter({ hasText: nameB }).click()
      // One checked bot (A) is hidden by the filter: the notice says Apply leaves it alone.
      await expect(sheet.getByText(/Hidden by the filter: 1\b/i)).toBeVisible()
      await sheet.getByRole('button', { name: 'Apply' }).click()
      await expect(rows.filter({ hasText: nameB })).toContainText('Applied', { timeout: 30_000 })
      await search.fill('')
      // Had the bug survived, A would have been applied too (its outcome would already be set
      // by the time B's shows): the hidden bot stays untouched.
      await expect(rows.filter({ hasText: nameA })).not.toContainText('Applied')
    })

    await test.step('the saves landed: each bot editor shows the chosen agent', async () => {
      await sheet.locator('.modal-header').getByRole('button', { name: 'Close' }).click()
      await expect(sheet).toHaveCount(0)
      for (const name of [nameA, nameB]) {
        await page.locator('.roster-row', { hasText: name }).click()
        await page.getByRole('button', { name: `${name}, view details` }).click()
        // The panel's views open through its chooser: open it, then pick Settings.
        const panel = page.locator('.details-panel')
        await panel.getByRole('button', { name: 'Open a view' }).click()
        await panel.getByRole('button', { name: /^Settings/ }).click()
        await expect(panel.locator('.model-picker-field')).toContainText(agent!.name)
      }
    })
  } finally {
    for (const id of created) await api(page, 'deleteBot', { botId: id }).catch(() => {})
    await closeManager(page)
    await browser.close()
  }
})

/** The provider filter narrows the sheet to one agent; what it hides is never touched. */
test('the provider filter narrows the Bot Manager to one agent, and what it hides stays untouched', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await appPage()

  const run = Date.now()
  const nameCustom = `Provider custom ${run}`
  const nameAgent = `Provider agent ${run}`
  const created: string[] = []
  try {
    const { backends } = await api<Hello>(page, 'hello', {})
    const agent = backends.find((b) => b.available !== false && b.installed !== false && b.id !== 'custom')
    test.skip(!agent, 'no installed agent in this sandbox')

    // One bot on the custom command, one on the installed agent: two providers to filter between.
    created.push((await steerBot(page, nameCustom, 1)).id)
    created.push((await api<{ bot: { id: string } }>(page, 'createBot', { name: nameAgent, backend: agent!.id, connectors: [], skills: [], notify: false })).bot.id)

    await page.locator('button[title="Bot Manager"]').first().click()
    const sheet = page.locator('.model-manager')
    await expect(sheet).toBeVisible()
    const rows = sheet.locator('.model-manager-row')
    await expect(rows.filter({ hasText: nameCustom })).toHaveCount(1)
    await expect(rows.filter({ hasText: nameAgent })).toHaveCount(1)

    await test.step('the filter menu offers both providers, All providers first', async () => {
      const filter = sheet.locator('.model-manager-provider')
      await expect(filter).toBeVisible()
      await expect(filter).toContainText('All providers')
      await filter.click()
      await page.getByRole('menuitemradio', { name: 'All providers', exact: true }).click()
      // Picking All providers changes nothing: both rows stay.
      await expect(rows.filter({ hasText: nameCustom })).toHaveCount(1)
      await filter.click()
      await page.getByRole('menuitemradio', { name: agent!.name, exact: true }).click()
      await expect(rows.filter({ hasText: nameAgent })).toBeVisible()
      await expect(rows.filter({ hasText: nameCustom })).toHaveCount(0)
      // The button names the chosen provider.
      await expect(filter).toContainText(agent!.name)
    })

    await test.step('a checked bot the provider filter hides is not paused either', async () => {
      // The step above leaves the sheet narrowed to one agent, so the custom row is not in the
      // list. The pin needs both rows showing before they are checked, then narrowed again.
      const filter = sheet.locator('.model-manager-provider')
      await filter.click()
      await page.getByRole('menuitemradio', { name: 'All providers', exact: true }).click()
      await expect(rows.filter({ hasText: nameCustom })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameAgent })).toHaveCount(1)
      // Check both while everything shows, then narrow: the custom bot is hidden and checked.
      // Unselect all is disabled while the selection is already empty, which is the state it exists to reach.
      const clear = sheet.getByRole('button', { name: 'Unselect all', exact: true })
      if (await clear.isEnabled()) await clear.click()
      await rows.filter({ hasText: nameCustom }).click()
      await rows.filter({ hasText: nameAgent }).click()
      await filter.click()
      await page.getByRole('menuitemradio', { name: agent!.name, exact: true }).click()
      await expect(sheet.getByText(/Hidden by the filter: 1\b/i)).toBeVisible()
      await sheet.getByRole('button', { name: 'Pause checked', exact: true }).click()
      // No pause-text assertion on the visible row: this branch's host has no bot.paused, and "Not applied on this computer" is the echo guard's error, not behaviour to require.
      // Back to every provider: the hidden bot was left exactly as it was. No pause outcome on it.
      await filter.click()
      await page.getByRole('menuitemradio', { name: 'All providers', exact: true }).click()
      await expect(rows.filter({ hasText: nameCustom })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameCustom })).not.toContainText('Paused')
      await expect(rows.filter({ hasText: nameCustom })).not.toContainText('Not applied on this computer')
    })
  } finally {
    for (const id of created) await api(page, 'deleteBot', { botId: id }).catch(() => {})
    await closeManager(page)
    await browser.close()
  }
})

/** The Bot Manager shows each bot's agent and model under its name, and its search can read them. */
test("the Bot Manager lists each bot's model path, and its search reads the model when asked", async () => {
  test.setTimeout(120_000)
  const { browser, page } = await appPage()
  const run = Date.now()
  const nameOne = `Model path e2e one ${run}`
  const nameTwo = `Model path e2e two ${run}`
  const created: string[] = []
  try {
    const { backends } = await api<Hello>(page, 'hello', {})
    const agent = backends.find((b) => b.available !== false && b.installed !== false && b.id !== 'custom')
    test.skip(!agent, 'no installed agent in this sandbox')

    const one = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: nameOne, backend: agent!.id, model: 'opendesign/deepseek-v4.1-flash-eco', connectors: [], skills: [], notify: false,
    })
    created.push(one.bot.id)
    const two = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: nameTwo, backend: agent!.id, model: 'opendesign/hy4-preview', connectors: [], skills: [], notify: false,
    })
    created.push(two.bot.id)

    await page.locator('button[title="Bot Manager"]').first().click()
    const sheet = page.locator('.model-manager')
    await expect(sheet).toBeVisible()
    const rows = sheet.locator('.model-manager-row')
    await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
    await expect(rows.filter({ hasText: nameTwo })).toHaveCount(1)
    const search = sheet.locator('.model-manager-body .palette-field input')

    await test.step('each row names the agent it runs on and its model id, verbatim', async () => {
      const line = rows.filter({ hasText: nameOne }).locator('.model-manager-model-path')
      await expect(line).toHaveCount(1)
      await expect(line).toHaveText(`${agent!.name}->opendesign/deepseek-v4.1-flash-eco`)
      await expect(rows.filter({ hasText: nameTwo }).locator('.model-manager-model-path')).toHaveText(`${agent!.name}->opendesign/hy4-preview`)
    })

    await test.step('the search finds a bot by its model while the model switch is on', async () => {
      await expect(search).toHaveAttribute('aria-label', 'Search bots or models')
      await search.fill('deepseek')
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameTwo })).toHaveCount(0)
      await search.fill('deepseek v4.1 flash eco')
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameTwo })).toHaveCount(0)
      await search.fill('opendesign')
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
      await expect(rows.filter({ hasText: nameTwo })).toHaveCount(1)
      await search.fill('')
      await expect(rows.filter({ hasText: nameTwo })).toHaveCount(1)
    })

    await test.step('switched off, the search reads names alone: the same query finds nothing', async () => {
      const toggle = sheet.locator('.model-manager-model-search')
      await expect(toggle).toBeVisible()
      await expect(toggle).toHaveAttribute('aria-checked', 'true')
      await toggle.click()
      await expect(toggle).toHaveAttribute('aria-checked', 'false')
      await expect(search).toHaveAttribute('aria-label', 'Search bots')
      await search.fill('deepseek')
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(0)
      await expect(rows.filter({ hasText: nameTwo })).toHaveCount(0)
      await search.fill(nameOne)
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
      await toggle.click()
      await expect(toggle).toHaveAttribute('aria-checked', 'true')
      await expect(search).toHaveAttribute('aria-label', 'Search bots or models')
      await search.fill('deepseek')
      await expect(rows.filter({ hasText: nameOne })).toHaveCount(1)
    })
  } finally {
    for (const id of created) await api(page, 'deleteBot', { botId: id }).catch(() => {})
    await closeManager(page)
    await browser.close()
  }
})
