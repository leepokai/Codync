import { app, ipcMain, Notification } from 'electron'
import { alertShows, type DesktopAlert, type DeviceLevel } from '../shared/alerts'
import { notificationFailure, type ErrorReport } from '../shared/error-report'
import type { WindowCommand } from '../shared/ipc'
import { identity } from './environment'
import { prefs } from './host-controller'

// Hosts' alerts as system notifications (shared/alerts.ts). Off by default: a phone paired to the
// same computer gets each one as a push, so turning both on alerts twice.

const PREF = 'notificationLevel'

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

function show(alert: DesktopAlert, send: (command: WindowCommand) => void, report: (report: ErrorReport) => void) {
  if (!alertShows(level(), alert.rings) || !Notification.isSupported()) return
  const notification = new Notification({ title: alert.title, body: alert.body })
  const forget = () => void shown.delete(notification)
  notification.on('click', () => {
    forget()
    send({ kind: 'openAlert', ref: alert.ref, alert: alert.kind, workflowId: alert.workflowId, threadId: alert.threadId })
  })
  notification.on('close', forget)
  notification.on('failed', (_e, error) => {
    forget()
    console.error(`notifications: couldn't show one: ${error}`)
    // Electron's message stays here; the report carries only the step that failed and its result code.
    report({ process: 'desktop-main', type: 'NotificationFailed', mechanism: 'notification', value: notificationFailure(String(error)), frames: [] })
  })
  shown.add(notification)
  notification.show()
}

/** `send` shows the chat window and gives it a command; `report` sends a notification that failed to error tracking. */
export function registerNotifications(send: (command: WindowCommand) => void, report: (report: ErrorReport) => void) {
  // Windows ties a toast (its name, and the click back to the app) to the Start Menu shortcut's ID, the installer's appId.
  if (process.platform === 'win32') app.setAppUserModelId(identity.appId)
  ipcMain.on('notifications:supported', (e) => (e.returnValue = Notification.isSupported()))
  takeOldSwitch()
  ipcMain.handle('notifications:level', () => level())
  ipcMain.handle('notifications:setLevel', (_e, next: DeviceLevel) => {
    prefs.set(PREF, next)
    return level()
  })
  ipcMain.on('notifications:show', (_e, alert: DesktopAlert) => show(alert, send, report))
}
