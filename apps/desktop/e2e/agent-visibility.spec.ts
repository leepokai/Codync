import { test, expect } from '@playwright/test'
import type { Hello } from '../src/shared/models'
import { api, attach, dropLoginProfile, loginProfilesOf, openPage, signedInAccount, standInAgent, typeMessage, useEnglish } from './sandbox.ts'

test.skip(process.platform === 'win32', 'The stand-in agent is a script: not on Windows.')
useEnglish()

test('a saved bot keeps its default login when the host cannot report sign-in', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const agent = await standInAgent(page, 'devin')
    const { backends } = await api<Hello>(page, 'hello', {})
    test.skip(backends.find((b) => b.id === agent.id)?.signedIn != null, 'The stand-in must have an unknown default login state.')
    const name = 'Existing default login fixture'
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: agent.id, connectors: [], skills: [], notify: false })
    botId = bot.id
    await page.reload()
    await openPage(page, 'Extensions')
    await page.getByRole('tab', { name: 'Login profiles' }).click()
    await expect(page.locator(`[data-agent="${agent.id}"]`)).toContainText('Default login profile')
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.thread-option[title="Model"]').first().click()
    await expect(page.locator('.model-picker[data-open]').getByRole('button', { name: `${agent.name} · Default login profile` })).toHaveAttribute('aria-pressed', 'true')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.reload()
    await browser.close()
  }
})

test('the desktop login list and chat share agent visibility without changing an existing conversation', async () => {
  const { browser, page } = await attach()
  const oldHidden = await page.evaluate(() => localStorage.getItem('hiddenAgents'))
  const name = 'Agent visibility fixture'
  const login = 'Fixture account'
  const model = 'fixture-model'
  let botId: string | undefined
  let profileId: string | undefined
  try {
    const agent = await standInAgent(page, 'devin')
    // The existing setup creates a login on the stand-in, with no real account.
    profileId = await signedInAccount(page, agent, login, (id) => { profileId = id })
    const configured = async () => {
      await openPage(page, 'Extensions')
      await page.getByRole('tab', { name: 'Login profiles' }).click()
      const back = page.locator('.market-panel').getByRole('button', { name: 'Back', exact: true })
      if (await back.isVisible()) await back.click()
      return page.locator(`[data-agent="${agent.id}"]`)
    }
    const card = await configured()
    await expect(card).toContainText(login)
    await expect(page.getByRole('button', { name: 'Add agent', exact: true })).toBeVisible()

    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: agent.id, loginProfile: profileId, model, connectors: [], skills: [], notify: false })
    botId = bot.id
    const chat = async () => {
      await openPage(page, 'Bots')
      await page.locator('.roster-row', { hasText: name }).click()
      return page.locator('.thread-option[title="Model"]').first()
    }
    const picker = page.locator('.model-picker[data-open]')
    const seat = picker.getByRole('button', { name: `${agent.name} · ${login}`, exact: true })
    let chip = await chat()
    await chip.click()
    await expect(seat).toHaveAttribute('aria-pressed', 'true')
    await expect(picker.getByRole('option', { name: new RegExp(model) })).toHaveAttribute('aria-selected', 'true')
    await page.keyboard.press('Escape')
    await typeMessage(page, 'Before hiding')
    const answer = page.getByRole('log', { name: 'Messages' }).getByText(`Devin stand-in on ${profileId}, signed in`, { exact: true })
    await expect(answer).toHaveCount(1)

    await configured()
    await card.getByRole('button', { name: 'Hide from list' }).click()
    await expect(card).toHaveCount(0)
    await page.reload()
    await configured()
    await expect(card).toHaveCount(0)
    expect((await loginProfilesOf(page, agent.id)).find((p) => p.id === profileId)).toMatchObject({ name: login, signedIn: true })

    chip = await chat()
    await expect(chip).toContainText(`${login} · ${model}`)
    await chip.click()
    await expect(seat).toHaveCount(0)
    await expect(picker.getByRole('option')).toHaveCount(0)
    await expect(picker.getByRole('button', { name: 'Add agent' })).toBeVisible()
    await page.keyboard.press('Escape')
    await typeMessage(page, 'After reopening')
    await expect(answer).toHaveCount(2)

    await chip.click()
    await picker.getByRole('button', { name: 'Add agent' }).click()
    await expect(page.getByRole('tab', { name: 'Agents' })).toHaveAttribute('aria-selected', 'true')
    const catalogCard = page.locator('.agent-catalog-item', { has: page.locator('.agent-card').getByText(agent.name, { exact: true }) })
    await catalogCard.getByRole('button', { name: 'Unhide' }).click()
    await page.getByRole('tab', { name: 'Login profiles' }).click()
    await expect(card).toContainText(login)
    chip = await chat()
    await chip.click()
    await expect(seat).toHaveAttribute('aria-pressed', 'true')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (profileId) await dropLoginProfile(page, profileId).catch(() => {})
    await page.evaluate((previous) => {
      if (previous === null) localStorage.removeItem('hiddenAgents')
      else localStorage.setItem('hiddenAgents', previous)
    }, oldHidden)
    await page.reload()
    await browser.close()
  }
})
