import { test, expect } from '@playwright/test'
import { api, attach, echoBot } from './sandbox.ts'

/** In the real Chromium store, an oversized mirror is written under its share and stale mirrors are bounded too. */
test('mirror caches are bounded in the app storage', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  let botId: string | null = null
  let cacheKey = ''
  let originalCache: string | null = null
  try {
    botId = (await echoBot(page, `Mirror cache e2e ${stamp}`)).id
    await api(page, 'send', { botId, text: `mirror cache probe ${stamp}` })
    await expect(async () => {
      cacheKey = await page.evaluate((botId) => {
        for (let i = 0; i < localStorage.length; i++) {
          const key = localStorage.key(i)
          if (!key?.startsWith('codync-mirror-')) continue
          try {
            const cache = JSON.parse(localStorage.getItem(key)!) as { bots?: { id: string }[]; entries?: { botId: string }[] }
            if (cache.bots?.some((bot) => bot.id === botId) && cache.entries?.some((entry) => entry.botId === botId)) return key
          } catch {}
        }
        return ''
      }, botId)
      expect(cacheKey).not.toBe('')
    }).toPass({ timeout: 15_000 })

    originalCache = await page.evaluate((key) => localStorage.getItem(key), cacheKey)
    if (!originalCache) throw new Error('mirror cache key not found')
    const seeded = await page.evaluate(({ botId, stamp, key, original }) => {
      const cache = JSON.parse(original) as { bots: Record<string, unknown>[]; entries: { id: string; botId: string; seq: number; rev: number; data: Record<string, unknown> }[]; rev: number }
      const template = cache.entries.find((entry) => entry.botId === botId) ?? cache.entries[0]
      if (!template) throw new Error('mirror cache has no entry to copy')
      const large = (id: string, entryBotId: string, seq: number) => ({
        ...template,
        id,
        botId: entryBotId,
        seq,
        rev: cache.rev,
        data: { ...template.data, text: 'x'.repeat(350_000) },
      })
      cache.entries = Array.from({ length: 4 }, (_, i) => large(`cap-probe-${stamp}-${i}`, botId, i + 1))
      localStorage.setItem(key, JSON.stringify(cache))

      const empty = JSON.stringify({ stamp: 'probe', hostId: 'probe', rev: 1, bots: [], entries: [] })
      for (let i = 0; i < 8; i++) localStorage.setItem(`codync-mirror-local-small-${stamp}-${i}`, empty)
      const staleKey = `codync-mirror-local-stale-${stamp}`
      const failed = {
        ...template,
        id: `local-stale-${stamp}`,
        botId: 'stale-bot',
        seq: 0,
        data: { ...template.data, text: 'not yet on the computer', status: 'failed' },
      }
      localStorage.setItem(staleKey, JSON.stringify({
        stamp: 'probe', hostId: 'probe', rev: 9,
        bots: [{ ...(cache.bots[0] ?? {}), id: 'stale-bot', name: 'Stale bot' }],
        entries: [large(`stale-big-${stamp}`, 'stale-bot', 1), failed],
      }))
      return { staleKey, before: localStorage.getItem(key)!.length }
    }, { botId, stamp, key: cacheKey, original: originalCache })
    expect(seeded.before).toBeGreaterThan(1_200_000)

    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await api(page, 'send', { botId, text: `mirror cache save ${stamp}` })
    await expect.poll(async () => page.evaluate(({ key, staleKey }) => {
      const current = localStorage.getItem(key)
      const stale = localStorage.getItem(staleKey)
      return !!current && !!stale && current.length < 350_000 && stale.length < 350_000
    }, { key: cacheKey, staleKey: seeded.staleKey }), { timeout: 20_000 }).toBe(true)

    const final = await page.evaluate(({ key, staleKey }) => {
      const current = JSON.parse(localStorage.getItem(key)!) as { entries: { id: string }[] }
      const stale = JSON.parse(localStorage.getItem(staleKey)!) as { entries: { id: string; data?: { status?: string } }[]; historyBots?: string[]; rev: number }
      return {
        currentLength: localStorage.getItem(key)!.length,
        staleLength: localStorage.getItem(staleKey)!.length,
        currentEntries: current.entries.length,
        staleFailed: stale.entries.some((entry) => entry.id.startsWith('local-') && entry.data?.status === 'failed'),
        staleHistory: stale.historyBots?.includes('stale-bot') ?? false,
        staleRev: stale.rev,
      }
    }, { key: cacheKey, staleKey: seeded.staleKey })
    expect(final.currentLength).toBeLessThan(350_000)
    expect(final.staleLength).toBeLessThan(350_000)
    expect(final.staleFailed).toBe(true)
    expect(final.staleHistory).toBe(true)
    expect(final.staleRev).toBe(9)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(({ key, original, stamp }) => {
      for (let i = localStorage.length - 1; i >= 0; i--) {
        const candidate = localStorage.key(i)
        if (candidate?.includes(String(stamp))) localStorage.removeItem(candidate)
      }
      if (key && original) localStorage.setItem(key, original)
    }, { key: cacheKey, original: originalCache, stamp }).catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})
