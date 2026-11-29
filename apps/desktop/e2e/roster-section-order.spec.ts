import { test, expect, type Page } from '@playwright/test'
import { attach, api, setPref } from './sandbox.ts'

/**
 * A frozen lead's section is off the screen, but it is still a section: renaming another one or moving a
 * section must keep it in this device's saved order, or lifting the freeze shows it last (#608).
 */
test('a frozen lead\'s section keeps its place through a rename and a section move (#608)', async () => {
  const { page } = await attach()
  await setPref(page, 'macAccountOnboardingCompleted', true)
  await setPref(page, 'withoutAccount', true)
  if (await page.locator('.welcome').count()) await page.reload()
  await expect(page.locator('.welcome')).toHaveCount(0, { timeout: 15_000 })
  // Names of this run's own, so sections the sandbox has from other specs stay out of the assertions.
  const run = String(Date.now()).slice(-6)
  const lead = `Lead608${run}`
  const work = `Work608${run}`
  const home = `Home608${run}`
  const job = `Job608${run}`
  const ours = [lead, work, home, job]
  const made: string[] = []
  const groups = (page: Page) => page.locator('[data-roster-group]').evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.rosterGroup ?? ''))
  const mine = (names: string[]) => names.filter((name) => ours.includes(name))
  const shown = async (page: Page) => mine(await groups(page))
  const saved = async (page: Page, computer: string) => mine(await page.evaluate((id) => JSON.parse(localStorage.getItem('rosterSectionOrder') ?? '{}')[id] ?? [], computer) as string[])
  let computer = ''
  try {
    for (const section of [lead, work, home]) {
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name: section, backend: 'claude' })
      made.push(bot.id)
      await api(page, 'updateBot', { id: bot.id, section })
    }
    await api(page, 'setLead', { botId: made[0] })
    computer = (await page.locator('[data-section-computer]').first().getAttribute('data-section-computer'))!
    // Unfrozen, the sections stand by name.
    await expect.poll(() => shown(page)).toEqual([home, lead, work])

    // Alt+↑ on the lead's heading moves it to the top: the saved order is the one on screen.
    await page.locator(`[data-section-heading][title="${lead}"]`).focus()
    for (let i = 0; i < 6; i++) await page.keyboard.press('Alt+ArrowUp')
    expect(await saved(page, computer)).toEqual([lead, home, work])

    // Freeze the lead: its section leaves the screen.
    await setPref(page, 'freezeLeadAtTop', true)
    await expect.poll(() => shown(page)).toEqual([home, work])

    // Renaming a section on screen used to drop the hidden one from the saved order.
    await page.locator(`[data-section-heading][title="${work}"]`).click({ button: 'right' })
    await page.getByText('Rename section').click()
    await page.getByLabel('Section name').fill(job)
    await page.getByRole('button', { name: 'Save' }).click()
    await expect.poll(() => shown(page)).toEqual([home, job])
    expect(await saved(page, computer)).toEqual([lead, home, job])

    // Lift the freeze: every section is back, each where it was.
    await setPref(page, 'freezeLeadAtTop', false)
    await expect.poll(() => shown(page)).toEqual([lead, home, job])

    // A section moved while frozen keeps the hidden one in its slot too.
    await setPref(page, 'freezeLeadAtTop', true)
    await page.locator(`[data-section-heading][title="${job}"]`).focus()
    await page.keyboard.press('Alt+ArrowUp')
    expect(await saved(page, computer)).toEqual([lead, job, home])
    await setPref(page, 'freezeLeadAtTop', false)
    await expect.poll(() => shown(page)).toEqual([lead, job, home])
  } finally {
    await setPref(page, 'freezeLeadAtTop', false).catch(() => {})
    if (computer) {
      const orders = JSON.parse(await page.evaluate(() => localStorage.getItem('rosterSectionOrder') ?? '{}'))
      delete orders[computer]
      await setPref(page, 'rosterSectionOrder', orders).catch(() => {})
    }
    for (const id of made.reverse()) await api(page, 'deleteBot', { botId: id }).catch(() => {})
  }
})
