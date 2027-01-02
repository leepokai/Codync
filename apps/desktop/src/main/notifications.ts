import { app, ipcMain, Notification } from 'electron'
import { alertShows, type DesktopAlert, type DeviceLevel } from '../shared/alerts'
import type { AnalyticsEvent } from '../shared/analytics'
import { notificationOutcome, type ErrorReport } from '../shared/error-report'
import type { WindowCommand } from '../shared/ipc'
import { identity } from './environment'
import { openOutside } from './headless'
import { prefs } from './host-controller'

// Hosts' alerts as system notifications (shared/alerts.ts). Off by default: a phone paired to the
// same computer gets each one as a push, so turning both on alerts twice.

const PREF = 'notificationLevel'
/** The HRESULT of the last toast Windows settings blocked, until one shows again: Settings says notifications are off. */
const BLOCKED = 'notificationsBlocked'

/** This run's toast failures, each reported once. */
const failures = new Set<string>()

/** Shown and not yet clicked or closed: a notification nothing holds is collected, and its click lost. */
const shown = new Set<Notification>()

const level = (): DeviceLevel => (prefs.get(PREF) as DeviceLevel | undefined) ?? 'off'

/** The switch this setting replaced, read once: on was every alert. */
function takeOldSwitch() {
  const on = prefs.get('systemNotifications')
  if (on === undefined) return
  prefs.set(PREF, on === true ? 'all' : 'off')
  prefs.set('systemNotifications', undefined)
}

const clearBlocked = () => {
  if (prefs.get(BLOCKED) !== undefined) prefs.set(BLOCKED, undefined)
}

/** Where a failed toast goes: error tracking for a fault, analytics for one the user's settings blocked. */
export type NotificationSinks = { report: (report: ErrorReport) => void; track: (event: AnalyticsEvent) => void }

function failed(error: string, sinks: NotificationSinks) {
  const outcome = notificationOutcome(error, failures)
  if (outcome.kind === 'blocked') {
    prefs.set(BLOCKED, outcome.hresult)
    if (outcome.first) sinks.track({ event: 'notifications_blocked', hresult: outcome.hresult })
    return
  }
  console.error(`notifications: couldn't show one: ${error}`)
  // Electron's message stays here; the report carries only the step that failed and its result code.
  if (outcome.first) sinks.report({ process: 'desktop-main', type: 'NotificationFailed', mechanism: 'notification', value: outcome.value, frames: [] })
}

function show(alert: DesktopAlert, send: (command: WindowCommand) => void, sinks: NotificationSinks) {
  if (!alertShows(level(), alert.rings) || !Notification.isSupported()) return
  const notification = new Notification({ title: alert.title, body: alert.body })
  const forget = () => void shown.delete(notification)
  notification.on('click', () => {
    forget()
    send({ kind: 'openAlert', ref: alert.ref, alert: alert.kind, workflowId: alert.workflowId, threadId: alert.threadId })
  })
  notification.on('close', forget)
  notification.on('show', clearBlocked)
  notification.on('failed', (_e, error) => {
    forget()
    failed(String(error), sinks)
  })
  shown.add(notification)
  notification.show()
}

/** `send` shows the chat window and gives it a command; `sinks` take a notification that failed. */
export function registerNotifications(send: (command: WindowCommand) => void, sinks: NotificationSinks) {
  // Windows ties a toast (its name, and the click back to the app) to the Start Menu shortcut's ID, the installer's appId.
  if (process.platform === 'win32') app.setAppUserModelId(identity.appId)
  ipcMain.on('notifications:supported', (e) => (e.returnValue = Notification.isSupported()))
  takeOldSwitch()
  ipcMain.handle('notifications:level', () => level())
  ipcMain.handle('notifications:setLevel', (_e, next: DeviceLevel) => {
    prefs.set(PREF, next)
    return level()
  })
  ipcMain.handle('notifications:blocked', () => typeof prefs.get(BLOCKED) === 'string')
  // Windows only: the one system whose refusals Electron reports.
  // The notice goes once the user went to fix it; the next toast Windows refuses brings it back.
  ipcMain.handle('notifications:openSettings', () => {
    clearBlocked()
    return openOutside('ms-settings:notifications')
  })
  ipcMain.on('notifications:show', (_e, alert: DesktopAlert) => show(alert, send, sinks))
}
