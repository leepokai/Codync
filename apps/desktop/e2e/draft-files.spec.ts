import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot } from './sandbox.ts'
import type { ComposerDraftShelf } from '../src/shared/composer-drafts.ts'

/** Drops a small text file named `name` on the open chat's message box, as a drag from Finder does. */
const dropFile = (page: Page, name: string) => page.locator('.chat-view .composer').first().evaluate((box, name) => {
  const data = new DataTransfer()
  data.items.add(new File([`draft file ${name}`], name, { type: 'text/plain' }))
  box.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }))
}, name)

const openChat = async (page: Page, name: string) => {
  await page.locator('.roster-row', { hasText: name }).click()
  await expect(page.locator('.chat-view .composer-field .composer-input')).toBeVisible()
}

/** The names of the files the window's saved drafts hold (`draft-files.ts`'s IndexedDB shelf), those with `stamp`. */
const savedFiles = (page: Page, stamp: number) => page.evaluate((stamp) => new Promise<string[]>((resolve, reject) => {
  const opening = indexedDB.open('codync-draft-files')
  opening.onerror = () => reject(opening.error)
  opening.onsuccess = () => {
    const db = opening.result
    const all = db.transaction('drafts').objectStore('drafts').getAll()
    all.onerror = () => reject(all.error)
    all.onsuccess = () => {
      db.close()
      resolve((all.result as { name: string }[][]).flat().map((f) => f.name).filter((n) => n.includes(String(stamp))).sort())
    }
  }
}), stamp)

/**
 * The renderer loaded again, as reopening the app does: what the box shows comes back from the saved drafts. It waits
 * until the drafts hold `saved` first: a save still being written when the page goes is lost, which a person reopening
 * the app is never quick enough to see.
 */
const reopen = async (page: Page, stamp: number, saved: string[]) => {
  await expect.poll(() => savedFiles(page, stamp), 'the draft is saved').toEqual([...saved].sort())
  await page.reload()
  await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
}

/** The draft text IndexedDB holds for `draft`, waiting for the write as reopening the app would need it. */
const savedText = (page: Page, draft: string) => page.evaluate((draft) => new Promise<string | null>((resolve, reject) => {
  const opening = indexedDB.open('codync-draft-texts')
  opening.onerror = () => reject(opening.error)
  opening.onsuccess = () => {
    const db = opening.result
    const store = db.transaction('texts').objectStore('texts')
    const keys = store.getAllKeys()
    const values = store.getAll()
    let left = 2
    const done = () => {
      if (--left) return
      db.close()
      const index = (keys.result as unknown[][]).findIndex((key) => key[1] === draft)
      resolve(index < 0 ? null : String(values.result[index]))
    }
    keys.onerror = () => reject(keys.error)
    values.onerror = () => reject(values.error)
    keys.onsuccess = values.onsuccess = done
  }
}), draft)

/** Makes writes of the legacy draft record fail as they do once localStorage is full. Reloading restores it. */
const refuseLegacyDraftWrites = (page: Page, key: string) => page.evaluate((key) => {
  const original = Storage.prototype.setItem
  Object.defineProperty(Storage.prototype, 'setItem', {
    configurable: true,
    value(this: Storage, name: string, value: string) {
      if (name === key) throw new DOMException('quota', 'QuotaExceededError')
      original.call(this, name, value)
    },
  })
}, key)

/**
 * A chat's draft keeps its files, not only its text: switching chats and reopening the app bring the chip back, a
 * removed chip stays gone, and a sent message carries the file and leaves nothing behind in the box.
 */
test('a chat draft keeps its files across chats and reopening until sent or removed', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [first, second] = [`Draft files ${stamp}`, `Draft files other ${stamp}`]
  const ids: string[] = []
  try {
    for (const name of [first, second]) ids.push((await echoBot(page, name)).id)
    const kept = `kept-${stamp}.txt`
    const removed = `removed-${stamp}.txt`
    const chip = (name: string) => page.getByRole('button', { name: `Remove ${name}`, exact: true })

    await openChat(page, first)
    await dropFile(page, kept)
    await dropFile(page, removed)
    await expect(chip(kept)).toBeVisible()
    await expect(chip(removed)).toBeVisible()

    // Another chat's box has none of them; back in the first, both are there.
    await openChat(page, second)
    await expect(chip(kept)).toHaveCount(0)
    await openChat(page, first)
    await expect(chip(kept)).toBeVisible()

    // Reopened, both come back; one removed stays gone after the next reopening.
    await reopen(page, stamp, [kept, removed])
    await openChat(page, first)
    await expect(chip(kept)).toBeVisible()
    await expect(chip(removed)).toBeVisible()
    await chip(removed).click()
    await expect(chip(removed)).toHaveCount(0)
    await reopen(page, stamp, [kept])
    await openChat(page, first)
    await expect(chip(kept)).toBeVisible()
    await expect(chip(removed)).toHaveCount(0)

    // Sent: the message carries the file, the box is empty, and reopening brings nothing back.
    await page.locator('.chat-view .composer-field .composer-input').click()
    await page.keyboard.type('With the file')
    await page.keyboard.press('Enter')
    await expect(chip(kept)).toHaveCount(0)
    await expect.poll(async () => {
      const { entries } = await api<{ entries: unknown[] }>(page, 'history', { botId: ids[0], limit: 10 })
      return JSON.stringify(entries).includes(kept)
    }, { timeout: 20_000 }).toBe(true)
    await reopen(page, stamp, [])
    await openChat(page, first)
    await expect(chip(kept)).toHaveCount(0)
  } finally {
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('draft text moves out of localStorage and keeps saving when its writes fail', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Draft text ${stamp}`
  let botId = ''
  try {
    botId = (await echoBot(page, name)).id
    const { computerId } = await api<{ computerId: string }>(page, 'hello', {})
    const scope = JSON.stringify(['local', computerId])
    const legacyKey = `codync-drafts-v1-${scope}`
    const legacy = `legacy ${stamp}`
    const typed = `after quota ${stamp}`
    await page.evaluate(([key, draft, text]) => {
      localStorage.setItem(key, JSON.stringify([[draft, text]]))
    }, [legacyKey, botId, legacy] as const)

    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await openChat(page, name)
    const input = page.locator('.chat-view .composer-field .composer-input')
    await expect(input).toHaveAttribute('data-value', legacy)
    await expect.poll(() => savedText(page, botId), 'the legacy draft moved').toBe(legacy)
    await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), legacyKey)).toBe(null)

    await refuseLegacyDraftWrites(page, legacyKey)
    await input.fill(typed)
    await expect.poll(() => savedText(page, botId), 'the draft is saved outside localStorage').toBe(typed)
    await expect(page.getByText("Couldn't save the draft on this device.")).toHaveCount(0)

    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await openChat(page, name)
    await expect(input).toHaveAttribute('data-value', typed)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a draft store closed for a fresh demo opens again for the next save', async () => {
  const { browser, page } = await attach()
  type ProbeWindow = Window & { probeShelf?: ComposerDraftShelf }
  try {
    await page.evaluate(async () => {
      const modulePath = '/store/draft-files.ts'
      const { indexedDbTextShelf } = await import(/* @vite-ignore */ modulePath)
      const database = 'codync-draft-texts-probe'
      const shelf = indexedDbTextShelf(JSON.stringify(['probe', 'computer']), database)
      if (!shelf) throw new Error('IndexedDB is unavailable')
      ;(window as ProbeWindow).probeShelf = shelf
      await shelf.put('bot', 'before reset')
      document.body.dataset.draftStore = 'pending'
      const deleting = indexedDB.deleteDatabase(database)
      deleting.onerror = () => { document.body.dataset.draftStore = 'error' }
      deleting.onsuccess = () => { document.body.dataset.draftStore = 'deleted' }
    })
    await expect.poll(() => page.evaluate(() => document.body.dataset.draftStore)).toBe('deleted')
    const saved = await page.evaluate(async () => {
      const shelf = (window as ProbeWindow).probeShelf
      if (!shelf) return 'missing'
      try {
        await shelf.put('bot', 'after reset')
        const rows = await shelf.load()
        return rows.some(([draft, text]) => draft === 'bot' && text === 'after reset') ? 'saved' : 'not saved'
      } catch {
        return 'failed'
      }
    })
    expect(saved).toBe('saved')
  } finally {
    await browser.close()
  }
})
