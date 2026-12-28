import { test, expect } from '@playwright/test'
import { api, attach, openDetails, openPage, rosterRow, workBot } from './sandbox.ts'

const NO_NETWORK = 'Add this computer to a network to let its bots work on other computers.'

// docs/features/remote-computers.md (the bot's other computers): a computer in no network has no other computers for
// its bots, so the Computer tab's Other computers section says how to get some and links to the Network page.
test("a bot's Computer tab, on a computer in no network, points to the Network page for other computers", async () => {
  const { browser, page } = await attach()
  const name = `Other computers e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    const listed = await api<{ inNetwork: boolean }>(page, 'botComputers', { botId })
    test.skip(listed.inNetwork, "this sandbox's computer is in a network: the no-network state can't show")
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const section = (await openDetails(page, 'Computer')).locator('.other-computers')
    await expect(section.getByRole('heading', { name: 'Other computers' })).toBeVisible()
    await expect(section).toContainText(NO_NETWORK)
    await expect(section.locator('.other-computer')).toHaveCount(0)

    await section.getByRole('button', { name: 'Network', exact: true }).click()
    await expect(page.locator('.nav-rail').getByRole('button', { name: 'Network', exact: true })).toHaveAttribute('aria-current', 'page')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
