import { appFormat } from './app-format.ts'

/** "3:00 PM" today, "Tue 3:00 PM" another day. */
export function clockTime(ms: number, now: number): string {
  const time = appFormat.time(ms)
  return new Date(ms).toDateString() === new Date(now).toDateString() ? time : `${appFormat.shortWeekday(ms)} ${time}`
}
