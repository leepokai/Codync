import { test, expect } from '@playwright/test'
import { api, attach, e2eModule, openPage } from './sandbox.ts'

type LocalTokens = {
  agents: { id: string; name: string; enabled: boolean; status: string }[]
  rows: { agent: string; provider: string | null; model: string | null; input: number | null; total: number | null }[]
  filter: { range: string; agent?: string; model?: string }
  summary?: { total: number | null } | null
}
type Usage = { localTokens?: LocalTokens; providers: unknown[] }

/** Walks the actual Usage page entry point for observed local token usage, then restores the sandbox's opt-ins. */
test('The Usage page opts in per agent and filters local token counts', async () => {
  const { browser, page } = await attach()
  const usage = () => api<Usage>(page, 'usage', {})
  const initial = await usage()
  expect(initial.localTokens, 'this host must serve the additive localTokens payload').toBeDefined()
  const originalOptIn = initial.localTokens!.agents.map((a) => a.enabled)
  const originalRange = initial.localTokens!.filter.range
  try {
    const l10n = e2eModule('../src/shared/l10n.ts')
    const tr = async (english: string) => page.evaluate(async ([url, text]) => {
      const { translate } = await import(/* @vite-ignore */ url)
      return { en: translate(text, 'en', 'en'), zh: translate(text, 'zh', 'zh-CN') }
    }, [l10n, english] as const)
    const expected = async (english: string) => {
      const { en, zh } = await tr(english)
      return [en, zh]
    }
    await openPage(page, '用量' as 'Usage')
    const section = page.locator('[data-local-tokens="section"]')
    await expect(section).toBeVisible()
    for (const phrase of await expected('Observed token usage')) {
      if (await section.getByText(phrase, { exact: true }).count()) {
        await expect(section.getByText(phrase, { exact: true })).toBeVisible()
        break
      }
    }
    await expect(section).toContainText((await expected('Local CLI sessions · separate from plan limits'))[1])

    const codex = section.locator('[data-local-tokens-agent="codex"]')
    const codexSwitch = codex.getByRole('switch')
    expect(await codexSwitch.getAttribute('aria-checked')).toBe(originalOptIn[0] ? 'true' : 'false')
    if (!originalOptIn[0]) await codexSwitch.click()
    await expect(codexSwitch).toHaveAttribute('aria-checked', 'true')
    expect((await usage()).localTokens!.agents.find((a) => a.id === 'codex')?.enabled).toBe(true)
    expect((await usage()).localTokens!.agents.find((a) => a.id === 'pi')?.enabled).toBe(originalOptIn[1])

    // Time range filter, through the segmented control on the Usage page.
    const seven = (await expected('Last 7 days'))[1]
    const today = (await expected('Today'))[1]
    const tab7 = section.getByRole('tab', { name: seven })
    await tab7.click()
    await expect(tab7).toHaveAttribute('aria-selected', 'true')
    await expect.poll(async () => (await usage()).localTokens!.filter.range).toBe('7d')
    await section.getByRole('tab', { name: today }).click()
    await expect(section.getByRole('tab', { name: today })).toHaveAttribute('aria-selected', 'true')
    await expect.poll(async () => (await usage()).localTokens!.filter.range).toBe('today')

    // Agent and model filters are offered once opted-in rows exist; only synthetic logs would guarantee rows here.
    const current = await usage()
    if (current.localTokens!.rows.length > 0) {
      const model = current.localTokens!.rows.find((r) => r.model)?.model
      if (model) {
        await section.locator('.choice-picker').nth(1).click()
        await page.getByRole('menuitemradio', { name: model }).click()
        await expect.poll(async () => (await usage()).localTokens!.filter.model).toBe(model)
      }
      const agent = current.localTokens!.rows[0].agent
      await section.locator('.choice-picker').nth(0).click()
      const name = current.localTokens!.agents.find((a) => a.id === agent)?.name ?? agent
      await page.getByRole('menuitemradio', { name: await tr(name).then((t) => t.zh) }).click()
      await expect.poll(async () => (await usage()).localTokens!.filter.agent).toBe(agent)
    }
  } finally {
    for (let i = 0; i < initial.localTokens!.agents.length; i++) {
      const agent = initial.localTokens!.agents[i]
      if (agent.enabled !== originalOptIn[i]) await api(page, 'setLocalTokensOptIn', { id: agent.id, enabled: originalOptIn[i] }).catch(() => {})
    }
    await api(page, 'usage', { localTokens: { range: originalRange } }).catch(() => {})
    await page.reload().catch(() => {}) // Closes Settings, which would cover the next spec's window.
    await browser.close()
  }
})
