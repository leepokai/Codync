import { test, expect, type Page } from '@playwright/test'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { api, artifactBot, attach, echoBot, frames, openGeneralSettings, openPage, pick, setPref } from './sandbox.ts'

// The voice input shortcut's tap after its double tap (#385): Settings → General picks Send or Stop without
// sending, and on Stop the words stay in the composer. The ⌘ key watcher lives in the main process, so the taps go
// in where the chat window takes them (`queueVoiceKey`); dictation runs on the OpenAI engine against a local server
// with a tone for the microphone, as in dictation-send.spec.ts.

/** Hands the composer a tap of the shortcut, through the module instance the window itself loaded. */
async function voiceKey(page: Page, key: 'double' | 'tap') {
  await page.evaluate(async (key) => {
    const url = performance.getEntriesByType('resource').map((e) => e.name).find((n) => n.includes('/chat/voice-shortcut-keys.ts'))
    if (!url) throw new Error('voice-shortcut-keys.ts is not loaded')
    const { queueVoiceKey } = (await import(url)) as { queueVoiceKey: (key: string) => void }
    queueVoiceKey(key)
  }, key)
}

async function recordByShortcut(page: Page) {
  // A double tap reaches the window as the key watcher reports it (CommandTaps): its first tap, then the double.
  await voiceKey(page, 'tap')
  await voiceKey(page, 'double')
  // A recording must last half a second to be sent: its time reads 0:01 once it has.
  await expect(page.locator('.dictation-bar').getByRole('timer', { name: 'Listening, 0:01' })).toBeVisible({ timeout: 5_000 })
}

async function dictateByShortcut(page: Page) {
  await recordByShortcut(page)
  await voiceKey(page, 'tap')
  await expect(page.locator('.dictation-bar')).toHaveCount(0, { timeout: 20_000 })
}

/**
 * Runs `check` where dictation hears "check the parser" in whatever is said, on the bot it creates with `createBot`. The
 * words arrive once `heard`, left out: at once, is over, and not at all when it fails.
 */
async function dictating(check: (page: Page, add: (bot: { id: string }) => void) => Promise<void>, heard: () => Promise<void> = async () => {}) {
  const { browser, page } = await attach()
  test.skip(!(await page.evaluate(() => window.codync.speech.available)), 'The voice input shortcut needs on-device speech (macOS).')
  const compatible = createServer((req, res) => {
    res.setHeader('Content-Type', 'application/json')
    req.resume()
    req.on('end', async () => {
      const isSpeech = req.url?.includes('/audio/transcriptions')
      if (isSpeech) await heard().catch(() => { res.statusCode = 500 })
      res.end(isSpeech ? '{"text":"check the parser"}' : '{"data":[{"id":"whisper-1"}]}')
    })
  })
  await new Promise<void>((done) => compatible.listen(0, '127.0.0.1', done))
  const address = `http://127.0.0.1:${(compatible.address() as AddressInfo).port}`
  const bots: string[] = []
  const before = await page.evaluate(() => window.codync.speech.shortcut())
  try {
    await page.evaluate(() => window.codync.speech.setShortcut('off'))
    await setPref(page, 'voiceShortcutTap', 'send')
    await page.reload()
    await api(page, 'setVoiceServer', { provider: 'openai', url: address })
    await api(page, 'setVoiceKey', { provider: 'openai', key: 'sk-e2e-local' })
    await setPref(page, 'dictationEngine', 'openai')
    await page.evaluate(() => {
      navigator.mediaDevices.getUserMedia = async () => {
        const ctx = new AudioContext()
        const tone = ctx.createOscillator()
        const out = ctx.createMediaStreamDestination()
        tone.connect(out)
        tone.start()
        return out.stream
      }
    })
    await check(page, (bot) => bots.push(bot.id))
  } finally {
    await setPref(page, 'voiceShortcutTap', 'send')
    await setPref(page, 'dictationEngine', 'device')
    await page.evaluate((s) => window.codync.speech.setShortcut(s), before).catch(() => {})
    await api(page, 'setVoiceKey', { provider: 'openai', key: '' }).catch(() => {})
    await api(page, 'setVoiceServer', { provider: 'openai', url: '' }).catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId })
    await page.reload().catch(() => {})
    await browser.close()
    compatible.close()
  }
}

test('Tap again to: Stop without sending keeps the words in the box, Send sends them', () => dictating(async (page, add) => {
  // Settings: the row shows only while the shortcut is on, and its choice changes the shortcut's detail.
  await openGeneralSettings(page)
  const shortcutRow = page.locator('.value-row', { hasText: 'Voice input shortcut' })
  await expect(shortcutRow).toBeVisible()
  await expect(page.locator('.value-row', { hasText: 'Tap again to' })).toHaveCount(0)
  await pick(page, 'Off', 'Right ⌘ twice', 'Voice input shortcut')
  await expect(page.locator('.value-row', { hasText: 'Tap again to' })).toBeVisible()
  await expect(shortcutRow).toContainText('tap the key once more to send.')
  await pick(page, 'Send', 'Stop without sending', 'Tap again to')
  await expect(shortcutRow).toContainText('tap the key once more to stop without sending.')
  expect(await page.evaluate(() => localStorage.getItem('voiceShortcutTap'))).toBe('"stop"')
  await openPage(page, 'Bots')

  const name = `Voice tap e2e ${Date.now()}`
  add(await echoBot(page, name))
  await page.locator('.roster-row', { hasText: name }).click()
  await page.locator('.composer .composer-input').fill('Please')

  // Stop: the words land in the box and nothing is sent.
  await dictateByShortcut(page)
  await expect(page.locator('.composer .composer-input')).toHaveAttribute('data-value', 'Please check the parser')
  // The words landing in the box is the app's decision to keep them there: a send would have shown within a few frames.
  await frames(page, 5)
  await expect(page.locator('.message.user')).toHaveCount(0)

  // Send: the same tap sends what was said.
  await setPref(page, 'voiceShortcutTap', 'send')
  await page.locator('.composer .composer-input').fill('Also')
  await dictateByShortcut(page)
  await expect(page.locator('.message.user').last()).toHaveText('Also check the parser', { timeout: 20_000 })
  await expect(page.locator('.composer .composer-input')).toHaveAttribute('data-value', '')
}))

/** Opens the artifact of a new bot: its viewer, and the button of its message box. */
async function openArtifact(page: Page, add: (bot: { id: string }) => void) {
  const name = `Voice artifact e2e ${Date.now()}`
  const bot = await artifactBot(page, name)
  add(bot)
  await api(page, 'send', { botId: bot.id, text: 'make-artifact' })
  await page.locator('.roster-row', { hasText: name }).click()
  await page.locator('.artifact-card').last().click()
  const layer = page.locator('.artifact-layer')
  const unfold = layer.getByRole('button', { name: 'Message about “Weekly report”', exact: true })
  await expect(unfold).toBeVisible()
  return { layer, unfold }
}

test("A double tap opens an artifact's message box, which folds away with the words said", () => dictating(async (page, add) => {
  const { layer, unfold } = await openArtifact(page, add)
  await recordByShortcut(page)
  await expect(layer.locator('.dictation-bar')).toBeVisible()
  // Folded while still recording, by Escape as the bar is the whole box: it goes once the words are in it, and keeps them.
  await expect(layer.getByRole('button', { name: 'Collapse', exact: true })).toBeHidden()
  await layer.locator('.composer .composer-input').press('Escape')
  await expect(layer.locator('.composer')).toHaveCount(0, { timeout: 20_000 })
  await unfold.click()
  await expect(layer.locator('.composer .composer-input')).toHaveAttribute('data-value', 'check the parser')
}))

test("An artifact's message box stays open when the words it waits for fail to come", () => dictating(async (page, add) => {
  const { layer, unfold } = await openArtifact(page, add)
  await unfold.click()
  const input = layer.locator('.composer .composer-input')
  const collapse = layer.getByRole('button', { name: 'Collapse', exact: true })
  await input.fill('Please')
  await recordByShortcut(page)
  await collapse.click()
  await page.getByRole('alertdialog', { name: 'Something went wrong' }).getByRole('button', { name: 'OK', exact: true }).click({ timeout: 20_000 })
  await expect(layer.locator('.dictation-bar')).toHaveCount(0)
  await expect(input).toHaveAttribute('data-value', 'Please')
  // With nothing to wait for it folds.
  await collapse.click()
  await expect(layer.locator('.composer')).toHaveCount(0)
}, () => Promise.reject(new Error('no words'))))

// Folding it unmounts the box at once with Reduce Motion, and once it has shrunk without.
for (const reducedMotion of ['no-preference', 'reduce'] as const) {
  test(`A message sent while dictating goes when the box is folded before its last words are in (motion: ${reducedMotion})`, () => {
    let sayWords = () => {}
    const words = new Promise<void>((resolve) => { sayWords = resolve })
    return dictating(async (page, add) => {
      await page.emulateMedia({ reducedMotion })
      const { layer, unfold } = await openArtifact(page, add)
      await unfold.click()
      const input = layer.locator('.composer .composer-input')
      await input.fill('Please')
      await recordByShortcut(page)
      await layer.getByRole('button', { name: 'Send', exact: true }).click()
      await expect(layer.locator('.dictation-bar')).toHaveText('Transcribing…')
      await layer.getByRole('button', { name: 'Collapse', exact: true }).click()
      sayWords()
      await expect(page.locator('.message.user').last()).toContainText('Please check the parser')
      await expect(layer.locator('.composer')).toHaveCount(0)
      // Nothing of it stays behind as a draft.
      await unfold.click()
      await expect(input).toHaveAttribute('data-value', '')
      await page.emulateMedia({ reducedMotion: null })
    }, () => words)
  })
}
