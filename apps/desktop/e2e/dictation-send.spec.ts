import { test, expect, type Page } from '@playwright/test'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { api, attach, echoBot, setPref } from './sandbox.ts'

// Send pressed while dictating after typed text (#446): what was said is transcribed first and goes in the same
// message, never dropped, unless the bar's X drops it. Dictation runs on the OpenAI engine against a local
// OpenAI-compatible server, and the microphone is a tone, so nothing real is recorded or billed.

/** Runs `use` in the chat of a bot that repeats what it's told. What is said comes back as "and the follow-up", once `heard` is over. */
async function dictating(use: (page: Page) => Promise<void>, heard: () => Promise<void> = async () => {}) {
  const { browser, page } = await attach()
  const compatible = createServer((req, res) => {
    res.setHeader('Content-Type', 'application/json')
    req.resume()
    req.on('end', async () => {
      const isSpeech = req.url?.includes('/audio/transcriptions')
      if (isSpeech) await heard()
      res.end(isSpeech ? '{"text":"and the follow-up"}' : '{"data":[{"id":"whisper-1"}]}')
    })
  })
  await new Promise<void>((done) => compatible.listen(0, '127.0.0.1', done))
  const address = `http://127.0.0.1:${(compatible.address() as AddressInfo).port}`
  const name = `Dictation send e2e ${Date.now()}`
  let botId: string | undefined
  try {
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
    botId = (await echoBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()

    await use(page)
  } finally {
    await setPref(page, 'dictationEngine', 'device')
    await api(page, 'setVoiceKey', { provider: 'openai', key: '' }).catch(() => {})
    await api(page, 'setVoiceServer', { provider: 'openai', url: '' }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId })
    await page.reload().catch(() => {}) // Brings back the real microphone and closes the tone.
    await browser.close()
    compatible.close()
  }
}

/** Starts dictating. A recording must last half a second to be sent: its time reads 0:01 once it has. */
async function record(page: Page) {
  await page.getByRole('button', { name: 'Dictate', exact: true }).click()
  await expect(page.locator('.dictation-bar').getByRole('timer', { name: 'Listening, 0:01' })).toBeVisible({ timeout: 5_000 })
}

test('Send while dictating sends the typed text with the words said so far', () => dictating(async (page) => {
  await page.locator('.composer .composer-input').fill('A')
  await record(page)
  await page.locator('.composer-send').click()

  await expect(page.locator('.message.user').last()).toHaveText('A and the follow-up', { timeout: 20_000 })
  await expect(page.locator('.composer .composer-input')).toHaveAttribute('data-value', '')
  await expect(page.locator('.dictation-bar')).toHaveCount(0)
}))

test('X while the words are on their way drops them with the send that waits for them', async () => {
  let arrive = () => {}
  const words = new Promise<void>((done) => { arrive = done })
  await dictating(async (page) => {
    const box = page.locator('.composer .composer-input')
    const bar = page.locator('.dictation-bar')
    await record(page)
    // Send works with an empty box, and waits for the words.
    await page.locator('.composer-send').click()
    await expect(bar).toHaveText('Transcribing…')
    await page.keyboard.type('Typed meanwhile')
    await bar.getByRole('button', { name: 'Discard dictation' }).click()
    await expect(bar).toHaveCount(0)
    arrive()

    // The next dictation's words come after the dropped ones, which never land.
    await record(page)
    await bar.getByRole('button', { name: 'Stop dictating' }).click()
    await expect(box).toHaveAttribute('data-value', 'Typed meanwhile and the follow-up')
    await expect(page.locator('.message.user')).toHaveCount(0)
  }, () => words)
})
