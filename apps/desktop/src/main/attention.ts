import { powerMonitor, type BrowserWindow } from 'electron'
import { headless } from './headless'

// Whether someone is looking at the chat window: it's shown and not minimized (a headless run's hidden window
// counts as shown: its test is the one looking), and the computer is in use (unlocked, input in the last 10 minutes). The window keeps its cloud computers connected only then, as a phone
// does in the foreground, since a connected device keeps a cloud computer awake (and billed).

const AWAY_SECONDS = 600
const CHECK_MS = 30_000
const UNATTENDED_GRACE_MS = 90_000

let attended = false
const listeners = new Set<(attended: boolean) => void>()
const wakeListeners = new Set<() => void>()

export const isAttended = () => attended

/** Calls `cb` on each change; the returned function stops it. */
export function onAttention(cb: (attended: boolean) => void) {
  listeners.add(cb)
  return () => void listeners.delete(cb)
}

/** Calls `cb` when the computer resumes or the screen unlocks. */
export function onWake(cb: () => void) {
  wakeListeners.add(cb)
  return () => void wakeListeners.delete(cb)
}

function setAttended(now: boolean) {
  if (now === attended) return
  attended = now
  for (const cb of listeners) cb(now)
}

function wake() {
  for (const cb of wakeListeners) cb()
}

export function watchAttention(window: BrowserWindow) {
  let last: boolean | null = null
  let grace: ReturnType<typeof setTimeout> | null = null
  const clearGrace = () => {
    if (!grace) return
    clearTimeout(grace)
    grace = null
  }
  const commit = (now: boolean) => {
    if (now) clearGrace()
    setAttended(now)
    if (now === last) return
    last = now
    if (!window.isDestroyed()) window.webContents.send('app:attended', now)
  }
  const isActive = () =>
    !window.isDestroyed() &&
    (headless || (window.isVisible() && !window.isMinimized())) &&
    powerMonitor.getSystemIdleState(AWAY_SECONDS) === 'active'
  const check = () => {
    if (window.isDestroyed()) return
    const now = isActive()
    if (now || !attended) {
      clearGrace()
      commit(now)
      return
    }
    if (last === null) {
      last = true
      window.webContents.send('app:attended', true)
    }
    if (!grace) {
      grace = setTimeout(() => {
        grace = null
        if (window.isDestroyed()) return
        commit(isActive())
      }, UNATTENDED_GRACE_MS)
    }
  }
  const unattendNow = () => {
    if (window.isDestroyed()) return
    clearGrace()
    commit(false)
  }
  // The renderer asks once it listens; until then, events only remember the state.
  window.webContents.ipc.handle('app:attended', () => {
    last = null
    check()
    return last
  })
  for (const event of ['show', 'hide', 'minimize', 'restore', 'focus'] as const) window.on(event as 'show', check)
  const handlers = {
    'lock-screen': () => unattendNow(),
    'unlock-screen': () => {
      check()
      wake()
    },
    suspend: () => unattendNow(),
    resume: () => {
      check()
      wake()
    },
  }
  powerMonitor.on('lock-screen', handlers['lock-screen'])
  powerMonitor.on('unlock-screen', handlers['unlock-screen'])
  powerMonitor.on('suspend', handlers.suspend)
  powerMonitor.on('resume', handlers.resume)
  const timer = setInterval(check, CHECK_MS)
  window.on('closed', () => {
    clearGrace()
    setAttended(false)
    clearInterval(timer)
    powerMonitor.off('lock-screen', handlers['lock-screen'])
    powerMonitor.off('unlock-screen', handlers['unlock-screen'])
    powerMonitor.off('suspend', handlers.suspend)
    powerMonitor.off('resume', handlers.resume)
  })
}
