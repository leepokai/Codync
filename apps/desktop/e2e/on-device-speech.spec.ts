import { test, expect, type Locator, type Page } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { rmSync, symlinkSync } from 'node:fs'
import { join } from 'node:path'
import { animationsDone, api, attach, echoBot, openVoiceSettings, sandbox, setPref, shoot, useEnglish, valueRow, withPrefs } from './sandbox.ts'

// On-device speech in the chat window (docs/features/on-device-speech.md), on a stand-in for the Mac's speech helper
// (speech-helper-stand-in.mjs): the language picked in the call settings sets what it does. Apple's recognizers have
// their own tests (apps/speech-apple); dictation with a provider is dictation-send.spec.ts.
test.skip(process.platform !== 'darwin', 'Only the Mac has on-device speech.')
useEnglish()

const box = (page: Page) => page.locator('.composer .composer-input')
const pill = (page: Page) => page.locator('.composer-recording')
const composer = (page: Page) => page.locator('.composer')
const call = (page: Page) => page.locator('.call')
const dictate = (page: Page) => page.getByRole('button', { name: 'Dictate', exact: true })
/** Saves a picture of `target` with the test's results, once it stopped moving. */
async function shot(target: Locator, name: string) {
  await animationsDone(target)
  await shoot(target, test.info().outputPath(`${name}.png`))
}
const NO_INTERNET = 'Speech for this language has to be downloaded once. Connect to the internet, then try again.'

/** Where the app looks for the speech helper first. */
const helperPath = () => join(sandbox().home, 'codync-speech')
/** Whether a helper runs, which has the microphone open. */
const microphoneIsOpen = () => execFileSync('ps', ['-axwwo', 'command='], { encoding: 'utf8' }).includes(helperPath())

/** Runs `use` in the chat of a bot that repeats what it's told, with on-device speech heard in `language`. */
async function chatting(language: string, use: (page: Page) => Promise<void>) {
  const helper = helperPath()
  rmSync(helper, { force: true })
  symlinkSync(join(__dirname, 'speech-helper-stand-in.mjs'), helper)
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { callEngine: 'device', dictationEngine: 'device', callLanguage: language })
  const name = `On-device speech e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // The window learns whether it has on-device speech as it loads.
    await page.reload()
    botId = (await echoBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await use(page)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId })
    await restore()
    rmSync(helper, { force: true })
    await page.reload().catch(() => {})
    await browser.close()
  }
}

test('Dictated words go after what was typed, and a send takes the last ones along', () => chatting('en-US', async (page) => {
  await box(page).fill('First:')
  await dictate(page).click()
  await expect(box(page)).toHaveAttribute('data-value', 'First: Run the tests')
  await expect(pill(page).getByRole('button', { name: 'Stop dictating' })).toBeVisible()
  await shot(composer(page), 'dictating')
  await page.locator('.composer-send').click()

  await expect(page.locator('.message.user').last()).toHaveText('First: Run the tests again.')
  await expect(box(page)).toHaveAttribute('data-value', '')
  await expect(pill(page)).toHaveCount(0)
}))

test('A page that reloads while dictating closes the microphone', () => chatting('en-US', async (page) => {
  await dictate(page).click()
  await expect(pill(page).getByRole('button', { name: 'Stop dictating' })).toBeVisible()
  expect(microphoneIsOpen()).toBe(true)
  await page.reload()
  await expect.poll(microphoneIsOpen).toBe(false)
}))

test("A language's first dictation waits for its speech model, and X stops that", () => chatting('de-DE', async (page) => {
  await dictate(page).click()
  await expect(pill(page)).toHaveText('Getting ready… 42%')
  await shot(composer(page), 'dictation-download')
  await pill(page).getByRole('button', { name: 'Cancel' }).click()
  await expect(pill(page)).toHaveCount(0)
  await expect(box(page)).toHaveAttribute('data-value', '')

  // One that arrives: it listens then, and the pill's stop brings the last words.
  await setPref(page, 'callLanguage', 'ja-JP')
  await dictate(page).click()
  await expect(pill(page)).toHaveText('Getting ready… 42%')
  await expect(box(page)).toHaveAttribute('data-value', 'Run the tests')
  await pill(page).getByRole('button', { name: 'Stop dictating' }).click()
  await expect(box(page)).toHaveAttribute('data-value', 'Run the tests again.')
  await expect(pill(page)).toHaveCount(0)
}))

test("A call waits for the language's speech model, then sends what is said", () => chatting('ja-JP', async (page) => {
  // Nothing is read aloud here: the voice stays on the bot's reply until the call ends.
  await page.evaluate(() => { SpeechSynthesis.prototype.speak = () => {} })
  await page.getByRole('button', { name: 'Call', exact: true }).click()
  await expect(page.locator('.call-line')).toHaveText('Getting Japanese (Japan) speech ready… 42%')
  await shot(call(page), 'call-download')
  await expect(page.locator('.call-bar').getByRole('button', { name: 'Interrupt' })).toBeVisible()
  await expect(page.locator('.call-line')).toHaveCount(0)
  await shot(call(page), 'call')
  await page.getByRole('button', { name: 'End call' }).click()

  await page.locator('.call-line-row').click()
  await expect(page.locator('.bot-conversation-rows .message.user')).toHaveText('Run the tests again.')
  await page.keyboard.press('Escape')
  await expect(page.locator('.bot-conversation')).toHaveCount(0)
}))

test('Without internet to get the speech model, dictation and a call say what to do', () => chatting('fr-FR', async (page) => {
  await dictate(page).click()
  await expect(page.getByText(NO_INTERNET)).toBeVisible()
  await shot(page.getByRole('alertdialog'), 'dictation-offline')
  await expect(pill(page)).toHaveCount(0)
  await page.getByRole('button', { name: 'OK' }).click()

  await page.getByRole('button', { name: 'Call', exact: true }).click()
  await expect(page.locator('.call-line')).toHaveText(NO_INTERNET)
  await shot(call(page), 'call-offline')
  await page.getByRole('button', { name: 'End call' }).click()
  await expect(page.locator('.call-bar')).toHaveCount(0)
}))

// Chromium has no name for the last two, and an older version saved the language with an underscore.
test('Settings lists the languages by name, and shows the saved one', () => chatting('ja_JP', async (page) => {
  await openVoiceSettings(page)
  const picker = valueRow(page, 'Language').locator('.choice-picker')
  await expect(picker).toHaveAttribute('title', 'Japanese (Japan)')
  await picker.click()
  await expect(page.getByRole('menuitemradio')).toHaveText([
    'System', 'American English', 'French (France)', 'German (Germany)', 'Japanese (Japan)', 'Kashmiri (India)', 'Multiple languages (India)',
  ])
  await expect(page.getByRole('menuitemradio', { checked: true })).toHaveText('Japanese (Japan)')
  await page.keyboard.press('Escape')
}))
