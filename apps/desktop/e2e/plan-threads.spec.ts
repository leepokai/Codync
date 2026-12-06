import { test, expect } from '@playwright/test'
import { api, attach, openPage, withPrefs, workBot } from './sandbox.ts'

// Plan threads (docs/plans/plan-threads.md): `/plan` from the chat opens one, its notice opens it in the panel beside
// the chat (the Threads page has it too),
// it lists with its group's threads (grouped by bot, under its bot's Plans; elsewhere marked a plan; Needs you while its
// start card waits), shows its plan in the panel beside it with the version
// (a saved row opens its own),
// says it is read only, and its start card starts a working thread linked both ways. The scripted agent
// host/tests/fixtures/work_agent.py runs a plan thread's `PLAN:<step>` words: `save` saves "# Fix the login",
// `propose` posts the start card. It is no agent Codync checked, so it plans on a throwaway copy (`hold: copy`).

interface Row { id: string; title: string; kind?: string; status: string; planDoc?: { version: number }; started?: string[]; fromPlan?: { task: string } }
const topic = 'Login PLAN:save PLAN:propose'

test('a plan opened with /plan shows its plan beside it, reads only, and its start card starts linked work', async () => {
  const { browser, page } = await attach()
  const name = `Plan e2e ${Date.now()}`
  let botId: string | undefined
  const work = async () => (await api<{ bot: { work: Row[] } }>(page, 'updateBot', { id: botId })).bot.work
  try {
    botId = (await workBot(page, name)).id
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()

    // The slash row fills in `/plan `; the topic sent opens the plan thread, and the chat's notice opens it.
    const field = page.locator('.composer:not(.thread-chat .composer) .composer-input')
    await field.fill('/pla')
    await page.getByRole('listbox', { name: 'Commands' }).getByRole('option', { name: /Plan/ }).click()
    await expect(field).toHaveAttribute('data-value', '/plan ')
    await field.fill(`/plan ${topic}`)
    await field.press('Enter')
    const notice = page.locator('.chat-plan-notice', { hasText: `Planning · ${topic}` })
    await expect(notice).toBeVisible()
    await expect.poll(async () => (await work()).find((t) => t.kind === 'plan')?.status).toBe('needsYou')

    // A plan takes no seat: the bot's Details lists it under Threads with the info button that says so.
    await page.locator('.work-capsule .work-capsule-open').click()
    const details = page.locator('.details-panel')
    const threads = details.locator('.details-section', { has: page.locator('.details-section-title', { hasText: /^Threads$/ }) })
    await expect(threads.locator('.work-row[data-work-status]', { hasText: topic }).getByRole('button', { name: 'Outside the thread limit' })).toBeVisible()

    // The notice opens the plan thread in the panel beside the chat, as its tab: the window stays on Bots.
    await notice.click()
    await expect(page.locator('.nav-rail-entry[data-page="bots"]')).toHaveAttribute('aria-current', 'page')
    await expect(details.locator('.thread-chat[data-work-thread]').filter({ visible: true }).locator('.thread-plan-line', { hasText: 'Planning · read only' })).toBeVisible()

    // On the Threads page: the plan, under Needs you while its start card waits.
    await openPage(page, 'Threads')
    await page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic }).click()
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true }).first()
    await expect(page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic })).toBeVisible()
    await expect(thread.locator('.thread-plan-line', { hasText: 'Planning · read only' })).toBeVisible()
    await thread.locator('.thread-plan-line', { hasText: 'Planning · read only' }).click()
    await expect(thread.locator('.thread-plan-hold')).toContainText('throwaway copy')

    // The plan opens beside it by default, as rendered Markdown, and its `v1` button and saved row name the version.
    const plan = page.locator('.plan-panel').filter({ visible: true })
    await expect(plan.locator('h1, .markdown').first()).toContainText('Fix the login')
    // The agent may save more than once (its prompt carries the topic from the chat too): the latest shows.
    const latest = (await work()).find((t) => t.kind === 'plan')?.planDoc?.version ?? 0
    expect(latest).toBeGreaterThan(0)
    await expect(plan).toHaveAttribute('data-plan-version', String(latest))
    await expect(page.getByRole('button', { name: 'Plan', exact: true }).filter({ hasText: `v${latest}` })).toBeVisible()
    await expect(thread.locator('.chat-plan-notice', { hasText: `Plan saved · v${latest}` })).toBeVisible()
    // An earlier save's row opens that version.
    if (latest > 1) {
      await thread.locator('.chat-plan-notice', { hasText: 'Plan saved · v1' }).click()
      await expect(plan).toHaveAttribute('data-plan-version', '1')
    }

    // The start card is the chat's choice card, here in the thread, answered by a press.
    // A later save ends an earlier card (`superseded`): the open one is the one with its choices.
    const card = thread.locator('.decision-card', { hasText: 'Start working on this plan?' }).filter({ has: page.getByRole('button', { name: /Start working/ }) })
    await expect(card).toBeVisible()
    await card.getByRole('button', { name: /Start working/ }).click()
    await expect.poll(async () => (await work()).find((t) => t.kind === 'plan')?.started?.length ?? 0).toBe(1)

    // Once it's no longer waiting it lists where its group puts it, marked a plan (grouped by folder, in its bot's
    // folder: under Recent), with no Plans section of its own; it links to the working thread, whose page links back.
    const planRow = page.locator('aside.sidebar .thread-row', { hasText: topic })
    await expect(planRow.locator('[title="Plan"]')).toBeVisible()
    await expect(page.locator('section[aria-label="Plans"]')).toHaveCount(0)
    const working = page.locator('.thread-plan-line', { hasText: 'Working · Fix the login' })
    await expect(working).toBeVisible()
    await working.click()
    const back = page.locator('.thread-plan-line', { hasText: `From plan · ${topic} · v` })
    await expect(back).toBeVisible()
    await back.click()
    await expect(page.locator('.thread-plan-line', { hasText: 'Planning · read only' })).toBeVisible()

    // The new-thread page's Plan first starts a plan thread (grouped by bot, the bot's heading starts one with it).
    const restore = await withPrefs(page, { threadsGroup: 'bot' })
    try {
      const section = page.locator('aside.sidebar').getByRole('group', { name, exact: true })
      await section.locator('.thread-section-toggle').hover()
      await section.getByRole('button', { name: 'New thread', exact: true }).click()
      const start = page.locator('.new-thread')
      const chip = start.getByRole('button', { name: 'Plan first' })
      await chip.click()
      await expect(chip).toHaveAttribute('aria-pressed', 'true')
      await start.getByRole('textbox').fill('Second PLAN:save')
      await start.getByRole('textbox').press('Enter')
      await expect.poll(async () => (await work()).find((t) => t.title === 'Second PLAN:save')?.kind).toBe('plan')
      // Grouped by bot, both plans are under their bot, apart below its other threads under Plans, unmarked there.
      const plans = section.getByRole('group', { name: 'Plans', exact: true })
      await expect(plans.locator('.thread-row', { hasText: 'Second PLAN:save' })).toBeVisible()
      await expect(plans.locator('.thread-row', { hasText: topic })).toBeVisible()
      await expect(plans.locator('[title="Plan"]')).toHaveCount(0)
      await expect(section.locator('.thread-group-rows > .thread-item .thread-row', { hasText: 'Fix the login' })).toBeVisible()
    } finally {
      await restore()
    }
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
