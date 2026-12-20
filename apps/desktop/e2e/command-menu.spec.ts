import { test, expect } from '@playwright/test'
import { api, attach, expectPlanUnavailable, planUnavailable, useEnglish } from './sandbox.ts'

useEnglish()

test('typing / lists the bot\'s commands, and the keyboard moves, picks and hides', async () => {
  const { browser, page } = await attach()
  // Digits only: the list matches any part of a name, and letters of a stamp could match a typed query.
  const run = String(Date.now())
  const name = `Command Bot ${run}`
  const { skill } = await api<{ skill: { id: string } }>(page, 'installSkill', { name: `Menu Skill ${run}`, description: 'Checks the list', instructions: 'Say hi.' })
  let botId: string | undefined
  const field = page.locator('.composer .composer-input')
  const list = page.getByRole('listbox', { name: 'Commands' })
  const rows = list.getByRole('option')
  const sent = async () => {
    const { entries } = await api<{ entries: { kind: string }[] }>(page, 'history', { botId })
    return entries.filter((e) => e.kind === 'user').length
  }
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [skill.id], mode: 'approveAll' })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()

    // Side question, New session, Context and Plan (a host with plan threads), then the bot's skill; no Fast mode (it is set in
    // the run options), and each row's symbol says where it comes from.
    await field.fill('/')
    await expect(rows).toHaveCount(5)
    await expect(rows.nth(0)).toContainText('Side question')
    await expect(rows.nth(1)).toContainText('New session')
    await expect(rows.nth(2)).toContainText('Context')
    await expect(rows.nth(2).locator('[data-symbol="chart.bar"]')).toHaveCount(1)
    await expect(rows.nth(3)).toContainText('Plan')
    await expect(rows.nth(3).locator('[data-symbol="list.bullet.clipboard"]')).toHaveCount(1)
    await expect(rows.nth(4)).toContainText('Checks the list')
    await expect(rows.nth(4).locator('[data-symbol="book.pages"]')).toHaveCount(1)
    // The outline every floating layer has.
    expect(await page.locator('.composer-menu').evaluate((el) => getComputedStyle(el, '::after').borderTopWidth)).toBe('1px')

    // ↑/↓ move the highlight, wrapping around the ends.
    await expect(rows.nth(0)).toHaveAttribute('aria-selected', 'true')
    await field.press('ArrowDown')
    await expect(rows.nth(1)).toHaveAttribute('aria-selected', 'true')
    await field.press('ArrowDown')
    await field.press('ArrowDown')
    await field.press('ArrowDown')
    await field.press('ArrowDown')
    await expect(rows.nth(0)).toHaveAttribute('aria-selected', 'true')
    await field.press('ArrowUp')
    await expect(rows.nth(4)).toHaveAttribute('aria-selected', 'true')

    // Off the end of the draft, they move the caret and leave the highlight.
    await field.press('Home')
    await field.press('ArrowDown')
    await expect(rows.nth(4)).toHaveAttribute('aria-selected', 'true')
    await field.press('End')

    // Return fills in the skill and sends nothing.
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', `/${skill.id} `)
    await expect(list).toHaveCount(0)
    expect(await sent()).toBe(0)

    // Tab picks a partly typed one.
    await field.fill(`/${skill.id.slice(0, -1)}`)
    await expect(rows).toHaveCount(1)
    await field.press('Tab')
    await expect(field).toHaveAttribute('data-value', `/${skill.id} `)

    // Return on Side question fills in `/side ` for the question and sends nothing.
    await field.fill('/side')
    await expect(rows).toHaveCount(1)
    await expect(rows.nth(0)).toContainText('Side question')
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '/side ')
    expect(await sent()).toBe(0)

    // Return on Plan fills in `/plan ` for the topic and sends nothing; without plan mode here (no OS sandbox for its
    // agent) it says why instead and leaves the draft.
    await field.fill('/plan')
    await expect(rows).toHaveCount(1)
    const unavailable = await planUnavailable(page, bot.id)
    if (unavailable) await expectPlanUnavailable(page, () => field.press('Enter'), unavailable.text)
    else {
      await field.press('Enter')
      await expect(field).toHaveAttribute('data-value', '/plan ')
    }
    expect(await sent()).toBe(0)

    // Escape hides the list and leaves the draft, until the draft changes.
    await field.fill('/')
    await expect(rows).toHaveCount(5)
    await field.press('Escape')
    await expect(list).toHaveCount(0)
    await expect(field).toHaveAttribute('data-value', '/')
    await field.fill('')
    await field.fill('/')
    await expect(rows).toHaveCount(5)

    // `/fast` lists nothing: Fast mode is no command.
    await field.fill('/fa')
    await expect(rows).toHaveCount(0)

    // Return on a skill whose name is typed out sends the message.
    await field.fill(`/${skill.id}`)
    await expect(rows).toHaveCount(1)
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '')
    await expect.poll(sent).toBe(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await api(page, 'removeSkill', { id: skill.id }).catch(() => {})
    await browser.close()
  }
})
