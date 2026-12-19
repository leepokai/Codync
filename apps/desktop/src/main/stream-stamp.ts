import { powerMonitor } from 'electron'

// What the main process puts beside each stream event it hands the window: when it sent it, and when the computer
// last woke from sleep, so the window can tell a change that waited on it from one that waited out a sleep.

let awakeSince = Date.now()

/** Notes each wake from sleep; call once the app is ready. */
export function watchWakes() {
  powerMonitor.on('resume', () => (awakeSince = Date.now()))
}

/** `sentAt` and `awakeSince` (both this clock, ms), the arguments after a stream event's payload. */
export const streamStamp = () => [Date.now(), awakeSince] as const
