import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'
import { appFormat } from './app-format.ts'
import { intlLocale } from './l10n.ts'

const at = new Date(2026, 9, 20, 15, 5).getTime()

/** The language saved in Settings, as `localStorage` holds it. */
function speak(language: string) {
  Object.defineProperty(globalThis, 'localStorage', { value: { getItem: () => JSON.stringify(language) }, configurable: true, writable: true })
}
afterEach(() => Object.defineProperty(globalThis, 'localStorage', { value: undefined, configurable: true, writable: true }))

test('dates, times and numbers follow the language chosen in Settings, not the computer', () => {
  speak('zh-Hant')
  assert.equal(appFormat.time(at), '下午3:05')
  assert.equal(appFormat.weekday(at), '星期二')
  assert.equal(appFormat.monthDay(at), '10月20日')
  assert.equal(appFormat.dateTime(at), '2026年10月20日 下午3:05')
  speak('de')
  assert.equal(appFormat.monthDay(at), '20. Okt.')
  assert.equal(appFormat.date(at), '20. Okt. 2026')
  assert.equal(appFormat.number(2000), '2.000')
})

test('a language chosen in Settings keeps the clock of the computer', () => {
  assert.equal(appFormat.time(at, intlLocale('en', 'de-DE')), '15:05')
  assert.equal(appFormat.time(at, intlLocale('de', 'en-US')).replace(/\s/, ' '), '3:05 PM')
  assert.equal(appFormat.dateTime(at, intlLocale('zh-Hant', 'fr-FR')), '2026年10月20日 15:05')
})

test('a language chosen in Settings takes effect at once', () => {
  speak('ja')
  assert.equal(appFormat.shortWeekday(at), '火')
  speak('ko')
  assert.equal(appFormat.shortWeekday(at), '화')
})

test('a computer that changes time zones writes the time of the place it is in', () => {
  const zone = process.env.TZ
  try {
    process.env.TZ = 'America/New_York'
    assert.equal(appFormat.time(Date.UTC(2026, 0, 20, 15), 'zh-Hant'), '上午10:00')
    process.env.TZ = 'America/Bogota'
    assert.equal(appFormat.time(Date.UTC(2026, 6, 20, 15), 'zh-Hant'), '上午10:00')
  } finally {
    if (zone === undefined) delete process.env.TZ
    else process.env.TZ = zone
  }
})

test('how long something took shows its two largest units', () => {
  const said = (language: string) => [0, 45.9, 180, 185, 7500, 7200].map((seconds) => appFormat.length(seconds, language))
  assert.deepEqual(said('en'), ['0s', '45s', '3m', '3m 5s', '2h 5m', '2h'])
  assert.deepEqual(said('zh-Hant'), ['0 秒', '45 秒', '3 分鐘', '3 分鐘 5 秒', '2 小時 5 分鐘', '2 小時'])
})
