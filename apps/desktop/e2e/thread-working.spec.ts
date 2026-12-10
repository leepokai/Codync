import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, sandbox, setPref, useEnglish, workBot } from './sandbox.ts'
useEnglish()

/** A scripted agent whose thread turn starts a tool call for each signal file the test writes, then stays on them. */
const gatedToolAgent = (count: number) => `import json,os,sys,threading,time
def send(m): sys.stdout.write(json.dumps(m)+"\\n"); sys.stdout.flush()
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":u}})
turn=[None]
def worker():
    for i in range(${count}):
        while not os.path.exists("tool-%d"%i):
            time.sleep(0.05)
        upd({"sessionUpdate":"tool_call","toolCallId":"t%d"%i,"title":"Check %d"%i,"kind":"execute","status":"in_progress"})
for line in sys.stdin:
    m=json.loads(line)
    meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt":
        turn[0]=m["id"]
        threading.Thread(target=worker,daemon=True).start()
    elif meth=="session/cancel" and turn[0] is not None: send({"jsonrpc":"2.0","id":turn[0],"result":{"stopReason":"cancelled"}})
`

function signalToolCall(botId: string, index: number) {
  writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', `tool-${index}`), '')
}

async function cleanUp(page: Page, botId: string | undefined) {
  if (!botId) return
  await api(page, 'stopWork', { botId }).catch(() => {})
  await api(page, 'stop', { botId }).catch(() => {})
  await api(page, 'deleteBot', { botId }).catch(() => {})
}

function threadRow(page: Page, title: string) {
  return page.locator('.details-panel .work-row[data-work-status]', { hasText: title })
}

async function openThread(page: Page, title: string) {
  await threadRow(page, title).locator('.work-row-open').click({ force: true })
  const thread = page.locator('.details-panel .thread-chat')
  await expect(thread).toBeVisible()
  return thread
}

async function closeThread(page: Page) {
  const details = page.locator('.details-panel')
  const tab = details.locator('.panel-tabs-row').getByRole('tab', { selected: true })
  const name = (await tab.getAttribute('title')) ?? ''
  await details.getByRole('button', { name: `Close ${name}` }).click()
  await expect(details.locator('.thread-chat')).toHaveCount(0)
}

test('a working thread counts its tool calls as they arrive', async () => {
  const { browser, page } = await attach()
  const script = test.info().outputPath('delayed_tool_agent.py')
  writeFileSync(script, gatedToolAgent(8))
  let botId: string | undefined
  try {
    const name = `Thread tool count e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'startThread', { botId, text: 'Count tools' })
    await openDetails(page, 'Details')
    const thread = await openThread(page, 'Count tools')

    const count = thread.locator('.working-tool-count')
    signalToolCall(bot.id, 0)
    await expect(count).toHaveText('1 tool call')
    signalToolCall(bot.id, 1)
    await expect(count).toHaveText('2 tool calls')
    await expect(thread.locator('.working')).toContainText('Check')
    await thread.locator('.working').screenshot({ path: test.info().outputPath('thread-tool-count.png') })
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a reopened thread lands on its newest turn and a reader above is not pulled down', async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Thread scroll e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await workBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const started = await api<{ taskId: string }>(page, 'startThread', { botId, text: 'Fill the thread' })
    await openDetails(page, 'Details')
    const thread = await openThread(page, 'Fill the thread')

    for (let i = 1; i <= 12; i += 1) {
      await api(page, 'send', { botId, taskId: started.taskId, text: `check ${i} with enough words to wrap the exchange in the narrow thread panel` })
      await expect(thread.locator('.chat-row', { hasText: `Thread check ${i} with enough words` })).toBeVisible({ timeout: 10_000 })
    }


    await api(page, 'send', { botId, taskId: started.taskId, text: 'finish HOLD:fill' })
    await expect(thread.locator('.working')).toBeVisible()
    await closeThread(page)
    await openDetails(page, 'Details')
    const reopened = await openThread(page, 'Fill the thread')
    const scroller = reopened.locator('.transcript')
    await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThanOrEqual(1)
    await expect(reopened.locator('.chat-row', { hasText: 'Thread check 12 with enough words' }).last()).toBeVisible()
    await reopened.screenshot({ path: test.info().outputPath('thread-open-at-latest.png') })

    await scroller.evaluate((el) => { el.scrollTop = 0 })
    const jump = reopened.locator('.jump-to-latest')
    await expect(jump).toBeVisible()
    const before = await scroller.evaluate((el) => el.scrollTop)
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-fill'), '')
    await expect(reopened).toContainText('Thread finish HOLD:fill:')
    expect(await scroller.evaluate((el) => el.scrollTop)).toBe(before)
    await page.screenshot({ path: test.info().outputPath('thread-scroll-not-stolen.png') })

    await jump.click()
    await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThanOrEqual(1)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('the unfolding working steps open on the newest and do not pull a reader down', async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const script = test.info().outputPath('many_tool_agent.py')
  writeFileSync(script, gatedToolAgent(30))
  let botId: string | undefined
  try {
    await setPref(page, 'showThinkingDetails', true)
    const name = `Thread steps scroll e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'startThread', { botId, text: 'Scroll the steps' })
    const initialCalls = 14
    for (let i = 0; i < initialCalls; i += 1) signalToolCall(bot.id, i)
    await openDetails(page, 'Details')
    const thread = await openThread(page, 'Scroll the steps')
    const count = thread.locator('.working-tool-count')
    await expect(count).toHaveText(`${initialCalls} tool calls`, { timeout: 12_000 })

    await thread.locator('.working-toggle').click()
    const steps = thread.locator('.working-steps')
    await expect(steps).toBeVisible()
    await expect.poll(() => steps.evaluate((el) => el.scrollHeight)).toBeGreaterThan(280)
    await expect.poll(() => steps.evaluate((el) => el.clientHeight)).toBe(280)
    expect(await steps.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThanOrEqual(1)

    await steps.evaluate((el) => {
      el.scrollTop = 0
      el.dispatchEvent(new Event('scroll'))
    })
    const before = await steps.evaluate((el) => el.scrollTop)
    signalToolCall(bot.id, initialCalls)
    await expect(count).toHaveText(`${initialCalls + 1} tool calls`)
    expect(await steps.evaluate((el) => el.scrollTop)).toBe(before)
    await steps.screenshot({ path: test.info().outputPath('working-steps-scroll-not-stolen.png') })
  } finally {
    await setPref(page, 'showThinkingDetails', false).catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

