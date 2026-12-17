import { test, expect, type Locator } from '@playwright/test'
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setViewport } from './sandbox.ts'

// The scripted approval agent (host/tests/fake_agent.py), with its request title and answer replaced by the kind of
// long unbroken Windows paths agents put in folder trust requests.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fake_agent.py')
const longPath = '~\\.codync\\worktrees\\57af40ee-7585-4ab5-89c1-a85f9684ca46\\35a3bece-8238-4de8-8f4e-99b06c507dd9'
const longTitle = `Add the folder ${longPath}`
const longOutcome = `Yes, trust ${longPath}`

function agentSource(secondRequest = false) {
  const source = readFileSync(agent, 'utf8')
    .replaceAll('"Edit a.txt"', JSON.stringify(longTitle))
    .replaceAll('"name":"Allow"', `"name":${JSON.stringify(longOutcome)}`)
  if (!secondRequest) return source
  const waitAndAnswer = `    ev.wait()
    ans=ev.answer
    upd({"sessionUpdate":"tool_call","toolCallId":"t2","title":${JSON.stringify(longTitle)},"kind":"edit","status":"pending"})
    nid[0]+=1; pid2=nid[0]
    ev2=threading.Event(); pending[pid2]=ev2
    send({"jsonrpc":"2.0","id":pid2,"method":"session/request_permission","params":{"sessionId":sid,"toolCall":{"toolCallId":"t2","title":${JSON.stringify(longTitle)},"kind":"edit","rawInput":{"command":"sed -i s/x/y/ b.txt"}},"options":[{"optionId":"allow","name":${JSON.stringify(longOutcome)},"kind":"allow_once"},{"optionId":"always","name":"Always","kind":"allow_always"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}})
    ev2.wait()`
  const withSecond = source.replace(/ {4}ev\.wait\(\)\r?\n {4}ans=ev\.answer/, () => waitAndAnswer)
  if (withSecond === source) throw new Error('fake_agent.py no longer has the permission wait this spec extends')
  return withSecond
}

/** Where the row, its text, outcome and chevron end; whether the text is ellipsized and nothing overflows the row. */
const measure = (line: Locator) =>
  line.evaluate((el) => {
    const part = (query: string) => el.querySelector(query)!.getBoundingClientRect()
    const row = el.getBoundingClientRect()
    const name = el.querySelector('.truncate')!
    const endEl = el.querySelector('.request-line-end')!
    const end = endEl.getBoundingClientRect()
    const chevron = part('.disclosure-chevron')
    return {
      rowRight: row.right,
      nameRight: name.getBoundingClientRect().right,
      endRight: end.right,
      chevronLeft: chevron.left,
      chevronRight: chevron.right,
      endVisible: end.width > 0,
      chevronVisible: chevron.width > 0,
      truncated: name.scrollWidth > name.clientWidth,
      endTruncated: endEl.scrollWidth > endEl.clientWidth,
      contained: el.scrollWidth <= el.clientWidth,
    }
  })

function expectContained(box: Awaited<ReturnType<typeof measure>>) {
  expect(box.truncated).toBe(true)
  expect(box.endTruncated).toBe(true)
  expect(box.endVisible).toBe(true)
  expect(box.chevronVisible).toBe(true)
  expect(box.nameRight).toBeLessThanOrEqual(box.rowRight + 0.5)
  expect(box.chevronLeft - box.endRight).toBeGreaterThanOrEqual(7.5)
  expect(box.chevronRight).toBeLessThanOrEqual(box.rowRight + 0.5)
  expect(box.contained).toBe(true)
}

test('long unbroken approval text stays inside its settled row', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  let botId: string | undefined
  try {
    await setViewport(cdp, 887, 825)
    const script = test.info().outputPath('permission_path_agent.py')
    writeFileSync(script, agentSource())
    const name = `Approval overflow e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    const card = page.locator('.permission-card')
    await expect(card).toContainText('Add the folder')
    await card.locator('.approval-answer').first().click()

    const line = page.locator('.request-line').last()
    await expect(line).toContainText('Yes, trust')
    expectContained(await measure(line))

    // The row is still the control that opens what the request asked with.
    await line.click()
    await expect(line).toHaveAttribute('aria-expanded', 'true')
    await expect(page.locator('.request-detail')).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('permission-path-overflow.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})

test('long unbroken approval outcomes stay inside a grouped request run', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  let botId: string | undefined
  try {
    await setViewport(cdp, 887, 825)
    const script = test.info().outputPath('permission_path_run_agent.py')
    writeFileSync(script, agentSource(true))
    const name = `Approval run overflow e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    for (let answer = 0; answer < 2; answer++) {
      const card = page.locator('.permission-card')
      await expect(card).toContainText('Add the folder')
      await card.locator('.approval-answer').first().click()
    }

    const line = page.locator('.request-line', { hasText: '· 2' }).last()
    await expect(line).toContainText('· 2')
    await expect(line).toContainText('Yes, trust')
    expectContained(await measure(line))

    await line.click()
    await expect(line).toHaveAttribute('aria-expanded', 'true')
    await expect(page.locator('.request-run-list')).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('permission-run-overflow.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
