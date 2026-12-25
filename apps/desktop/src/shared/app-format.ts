import { intlLocale, savedLanguage, systemLanguage } from './l10n.ts'

const styles = {
  time: { hour: 'numeric', minute: '2-digit' },
  weekday: { weekday: 'long' },
  shortWeekday: { weekday: 'short' },
  monthDay: { month: 'short', day: 'numeric' },
  monthDayTime: { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' },
  date: { month: 'short', day: 'numeric', year: 'numeric' },
  dateTime: { dateStyle: 'medium', timeStyle: 'short' },
} satisfies Record<string, Intl.DateTimeFormatOptions>

const appLocale = () => intlLocale(savedLanguage(), systemLanguage())

/** By style, language and the date's own offset: a format keeps the time zone it was made in, and a laptop travels. */
const made = new Map<string, Intl.DateTimeFormat>()

const writes = (style: keyof typeof styles) => (at: number, locale = appLocale()) => {
  const key = `${style} ${locale} ${new Date(at).getTimezoneOffset()}`
  let format = made.get(key)
  if (!format) made.set(key, format = new Intl.DateTimeFormat(locale, styles[style]))
  return format.format(at)
}

/**
 * What the system writes for the app (dates, times, numbers), in the app's own language: left to itself it writes them
 * in the computer's, so everything it writes names a locale (`app-format`, tools/repo-lint.mjs). As the phones' `AppFormat`.
 */
export const appFormat = {
  /** 3:45 PM */
  time: writes('time'),
  /** Wednesday */
  weekday: writes('weekday'),
  /** Wed */
  shortWeekday: writes('shortWeekday'),
  /** Oct 20 */
  monthDay: writes('monthDay'),
  /** Oct 20, 3:45 PM */
  monthDayTime: writes('monthDayTime'),
  /** Oct 20, 2026 */
  date: writes('date'),
  /** Oct 20, 2026, 3:45 PM */
  dateTime: writes('dateTime'),
  /** 2,000 */
  number: (value: number, locale = appLocale()) => value.toLocaleString(locale),
  /** How long something took: 45s, 3m 5s, 2h 5m. */
  length(seconds: number, locale = appLocale()) {
    const whole = Math.floor(seconds)
    const units = whole < 3600
      ? [{ unit: 'minute', amount: Math.floor(whole / 60) }, { unit: 'second', amount: whole % 60 }]
      : [{ unit: 'hour', amount: Math.floor(whole / 3600) }, { unit: 'minute', amount: Math.floor(whole / 60) % 60 }]
    const some = units.filter(({ amount }) => amount > 0)
    return (some.length ? some : units.slice(-1))
      .map(({ unit, amount }) => new Intl.NumberFormat(locale, { style: 'unit', unit, unitDisplay: 'narrow' }).format(amount)).join(' ')
  },
}
