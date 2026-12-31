import { test, expect } from '@playwright/test'
import { api, attach, expectPlanUnavailable, openDetails, openPage, planUnavailable, taskRow, withPrefs, workBot } from './sandbox.ts'
import { PLAN_HOLD } from '../src/shared/plans.ts'

// Plan threads (docs/features/plan-threads.md): `/plan` from the chat opens one, its notice opens it in the panel beside
// the chat (the Threads page has it too),
// it lists with its group's threads (grouped by bot, under its bot's Plans; elsewhere marked a plan; Needs you while its
// start card waits), shows its plan in the panel beside it with the version
// (a saved row opens its own),
// says it is read only, and its start card starts a working thread linked both ways. The scripted agent
// host/tests/fixtures/work_agent.py runs a plan thread's `PLAN:<step>` words: `save` saves "# Fix the login",
// `propose` posts the start card; the topic saves and proposes twice, so there are two versions and two cards. Only the
// OS sandbox holds a plan: on a computer without one for it (`planUnavailable`, a CI runner) the Plan item shows
// unavailable and says why, and a `/plan` sent anyway gets the host's refusal instead of a plan.

interface Row { id: string; title: string; kind?: string; status: string; planOpen?: boolean; planDoc?: { version: number }; started?: string[]; fromPlan?: { task: string } }
const topic = 'Login PLAN:save PLAN:propose PLAN:save PLAN:propose'

test('a plan opened with /plan shows its plan beside it, reads only, and its start card starts linked work', async () => {
  const { browser, page } = await attach()
  // The list starts grouped by folder (the default), whatever grouping the sandbox kept from an earlier run.
  const restorePrefs = await withPrefs(page, { threadsGroup: 'folder' })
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
    const planRowItem = page.getByRole('listbox', { name: 'Commands' }).getByRole('option', { name: /Plan/ })
    const unavailable = await planUnavailable(page, botId)
    if (unavailable) {
      // No plan mode here: the row says so and its dialog the host's why; a `/plan` sent anyway is refused with it.
      await expectPlanUnavailable(page, () => planRowItem.click(), unavailable.text)
      await field.fill(`/plan ${topic}`)
      await field.press('Enter')
      await expect(page.getByText(`The plan thread didn't open: ${unavailable.text.slice(0, 40)}`)).toBeVisible()
      expect((await work()).some((t) => t.kind === 'plan')).toBe(false)
      return
    }
    await planRowItem.click()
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
    // Its start card is open, so it reads needsYou and lists once (never also as an open plan).
    await expect(taskRow(threads, topic)).toHaveCount(1)
    await expect(taskRow(threads, topic).getByRole('button', { name: 'Outside the thread limit' })).toBeVisible()

    // The notice opens the plan thread in the panel beside the chat, as its tab: the window stays on Bots.
    await notice.click()
    await expect(page.locator('.nav-rail-entry[data-page="bots"]')).toHaveAttribute('aria-current', 'page')
    await expect(details.locator('.thread-chat[data-work-thread]').filter({ visible: true }).locator('.thread-plan-line', { hasText: 'Planning · read only' })).toBeVisible()

    // In that tab its `v2` button opens the plan as a tab of the bot's panel, as rendered Markdown (it showed the empty
    // chooser: the bot's panel has no Plan view), and a saved row opens its version there.
    const tabThread = details.locator('.thread-chat[data-work-thread]').filter({ visible: true })
    await expect(tabThread.locator('.chat-plan-notice', { hasText: 'Plan saved · v2' })).toBeVisible()
    await tabThread.getByRole('button', { name: 'Plan', exact: true }).filter({ hasText: 'v2' }).click()
    const tabPlan = details.locator('.plan-panel').filter({ visible: true })
    await expect(tabPlan.locator('h1, .markdown').first()).toContainText('Fix the login')
    await expect(tabPlan).toHaveAttribute('data-plan-version', '2')
    await expect(details.getByRole('tab', { name: topic }).and(page.locator('[aria-selected="true"]'))).toHaveCount(1)
    await details.getByRole('tab', { name: topic }).first().click()
    await details.locator('.thread-chat[data-work-thread]').filter({ visible: true }).locator('.chat-plan-notice', { hasText: 'Plan saved · v1' }).click()
    await expect(details.locator('.plan-panel').filter({ visible: true })).toHaveAttribute('data-plan-version', '1')
    // The plan's tab stays when the chat's notice shows the thread's tab again (it left the stored layout).
    await notice.click()
    await expect(details.locator('.plan-panel').filter({ visible: true })).toHaveCount(0)
    await expect(details.getByRole('tab', { name: topic })).toHaveCount(2)

    // On the Threads page: the plan, under Needs you while its start card waits.
    await openPage(page, 'Threads')
    await page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic }).click()
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true }).first()
    await expect(page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic })).toBeVisible()
    await expect(thread.locator('.thread-plan-line', { hasText: 'Planning · read only' })).toBeVisible()
    await thread.locator('.thread-plan-line', { hasText: 'Planning · read only' }).click()
    await expect(thread.locator('.thread-plan-hold')).toContainText(PLAN_HOLD)

    // The plan opens beside it by default, as rendered Markdown, and its `v1` button and saved row name the version.
    const plan = page.locator('.plan-panel').filter({ visible: true })
    await expect(plan.locator('h1, .markdown').first()).toContainText('Fix the login')
    // The latest of its two saves shows.
    await expect(plan).toHaveAttribute('data-plan-version', '2')
    await expect(page.getByRole('button', { name: 'Plan', exact: true }).filter({ hasText: 'v2' })).toBeVisible()
    await expect(thread.locator('.chat-plan-notice', { hasText: 'Plan saved · v2' })).toBeVisible()
    // An earlier save's row opens that version.
    await thread.locator('.chat-plan-notice', { hasText: 'Plan saved · v1' }).click()
    await expect(plan).toHaveAttribute('data-plan-version', '1')

    // The start card is the chat's choice card, here in the thread, answered by a press.
    // A later save ends an earlier card (`superseded`): the open one is the one with its choices.
    const card = thread.locator('.decision-card', { hasText: 'Start working on this plan?' }).filter({ has: page.getByRole('button', { name: /Start working/ }) })
    await expect(card).toBeVisible()
    await card.getByRole('button', { name: /Start working/ }).click()
    await expect.poll(async () => (await work()).find((t) => t.kind === 'plan')?.started?.length ?? 0).toBe(1)

    // Once it's no longer waiting it lists where its group puts it, marked a plan (grouped by folder, in its bot's
    // folder: under Recent), with no Plans section of its own; it links to the working thread, whose page links back.
    const planRow = page.locator('aside.sidebar .thread-row', { hasText: topic })
    // By symbol: without exported SF Symbols (Linux) the icon is an SVG with a <title>, not a title attribute.
    await expect(planRow.locator('[data-symbol="list.bullet.clipboard"]')).toBeVisible()
    await expect(page.locator('section[aria-label="Plans"]')).toHaveCount(0)
    // The chat's own panel, behind this page, still has the plan's thread as a tab.
    const working = page.locator('.thread-plan-line', { hasText: 'Working · Fix the login' }).filter({ visible: true })
    await expect(working).toBeVisible()
    await working.click()
    const back = page.locator('.thread-plan-line', { hasText: `From plan · ${topic} · v` }).filter({ visible: true })
    await expect(back).toBeVisible()
    await back.click()
    await expect(page.locator('.thread-plan-line', { hasText: 'Planning · read only' }).filter({ visible: true })).toBeVisible()

    // A second plan, from the chat again: grouped by bot, both are under their bot.
    await api(page, 'send', { botId, text: '/plan Second PLAN:save', clientNonce: `plan-second-${Date.now()}` })
    const restore = await withPrefs(page, { threadsGroup: 'bot' })
    try {
      const section = page.locator('aside.sidebar').getByRole('group', { name, exact: true })
      await expect.poll(async () => (await work()).find((t) => t.title === 'Second PLAN:save')?.kind).toBe('plan')
      // Its turn ends with no work started from it: it stays open (Planning), never done.
      await expect.poll(async () => (await work()).find((t) => t.title === 'Second PLAN:save')?.planOpen).toBe(true)
      // Grouped by bot, both plans are under their bot, apart above its other threads under Plans, unmarked there.
      const plans = section.getByRole('group', { name: 'Plans', exact: true })
      const second = plans.locator('.thread-row', { hasText: 'Second PLAN:save' })
      await expect(second).toBeVisible()
      await expect(plans.locator('.thread-row', { hasText: topic })).toBeVisible()
      await expect(plans.locator('[data-symbol="list.bullet.clipboard"]')).toHaveCount(0)
      const fix = section.locator('.thread-group-rows > .thread-item .thread-row', { hasText: 'Fix the login' })
      await expect(fix).toBeVisible()
      const above = await plans.evaluate((p, row) => (p.compareDocumentPosition(row as Node) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0, await fix.elementHandle())
      expect(above, 'the Plans section comes before the bot\'s other threads').toBe(true)
      await expect(page.locator('section[aria-label="Recent"] .thread-row', { hasText: 'Second PLAN:save' })).toHaveCount(0)
      // Its Plans label folds the plans (the bot's other threads stay) and unfolds them again.
      // Folded, it also names the mark of what its plans hold (a working plan), so its name only starts with Plans.
      const toggle = plans.getByRole('button', { name: /^Plans/ })
      await expect(toggle).toHaveAttribute('aria-expanded', 'true')
      await toggle.click()
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      await expect(plans.locator('.computer-roster-content')).toHaveAttribute('aria-hidden', 'true')
      await expect(fix).toBeVisible()
      await toggle.click()
      await expect(plans.locator('.computer-roster-content')).toHaveAttribute('aria-hidden', 'false')
      await expect(second).toBeVisible()
    } finally {
      await restore()
    }
    // The bot's Details keep the open plan once in Threads' dashed card, reading Planning.
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Details')
    const open = taskRow(panel.locator('.details-section .outlined-card.dashed'), 'Second PLAN:save')
    await expect(open).toHaveCount(1)
    await expect(open).toContainText('Planning')
  } finally {
    await restorePrefs()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
