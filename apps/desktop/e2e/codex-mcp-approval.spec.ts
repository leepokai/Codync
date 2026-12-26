import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { agents, animationsDone, api, attach, hostBinary, isStandIn, typeMessage } from './sandbox.ts'

// Codex's `app-server`, scripted: `approve <word>` starts two calls of one MCP tool, with `one` and `two`, then asks to
// approve the tool with `<word>`, as Codex does without naming the call (host/tests/fixtures/fake_codex.py).
const codex = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/fake_codex.py')

test("a Codex bot's approval of an MCP call opens to what that call returned", async () => {
  test.skip(process.platform === 'win32', 'The scripted Codex starts by its #! line, which Windows does not read.')
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const real = (await agents(page)).find((a) => a.id === 'codex')
    test.skip(!!real?.path && !isStandIn(real), "The host would file the scripted session in this computer's own Codex.")
    const name = `Codex approval ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `'${hostBinary()}' agent-native codex '${codex}'`, connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    const row = page.locator('.roster-row', { hasText: name })
    await row.click()
    const card = page.locator('.permission-card')
    // Has Codex ask to approve the tool with `word` and allows it: what the card, settled, opens to.
    const allow = async (word: string) => {
      await typeMessage(page, `approve ${word}`)
      await expect(card).toContainText(`{"text":"${word}"}`)
      await expect(row).toContainText('Needs approval')
      await card.getByRole('button', { name: 'Yes' }).click()
      // The turn ends with nothing left waiting.
      await expect(card).toHaveCount(0)
      await expect(page.locator('.working')).toHaveCount(0)
      await expect(row).not.toContainText('Needs approval')
      await page.locator('.request-line').last().click()
      const detail = page.locator('.request-detail').last()
      await expect(detail).toBeVisible()
      await animationsDone(page.locator('.reveal'))
      return detail
    }

    // The second call has those words: the card is that call's, so its Details have the result.
    const matched = await allow('two')
    await matched.getByRole('button', { name: 'Details' }).click()
    await expect(matched).toContainText('echoed two')
    await page.screenshot({ path: test.info().outputPath('matched.png') })
    // Neither call has: a card of its own, which can't tell what either returned.
    const alone = await allow('three')
    await expect(alone).toContainText('{"text":"three"}')
    await expect(alone).not.toContainText('echoed')
    await page.screenshot({ path: test.info().outputPath('alone.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
