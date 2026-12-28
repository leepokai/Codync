import { app, ipcMain } from 'electron'
import { errorReport, goneIsNoise, goneValue, type ErrorReport, type GoneDetails } from '../shared/error-report'
import type { HostController } from './host-controller'
import type { QuitLifecycle } from './quit-lifecycle'

/** Not crashes: a helper that exited normally, or was ended from outside (logout, shutdown, an update). */
const ENDED_FROM_OUTSIDE = new Set(['clean-exit', 'killed'])

/**
 * Error tracking: uncaught errors in the main process and the windows, and windows or helpers
 * that crashed, go to the host's loopback `reportError` (shared/error-report.ts). Returns the sender, for
 * failures other modules notice.
 */
export function registerErrorReports(host: HostController, quit: Pick<QuitLifecycle, 'isQuitting'>): (report: ErrorReport) => void {
  const send = (report: ErrorReport) => {
    // eslint-disable-next-line no-restricted-syntax -- a report that cannot reach the host has nowhere else to go
    host.call('reportError', report).catch(() => {})
  }
  // The monitor only watches: Electron still handles the error as before.
  process.on('uncaughtExceptionMonitor', (error) => send(errorReport(error, 'desktop-main', 'uncaught')))
  process.on('unhandledRejection', (reason) => {
    console.error('Unhandled rejection in the main process:', reason)
    send(errorReport(reason, 'desktop-main', 'unhandledrejection'))
  })
  ipcMain.on('app:reportError', (_e, report: ErrorReport) => send({ ...report, process: 'desktop-renderer' }))
  const gone = (type: string, mechanism: string, details: GoneDetails) => {
    if (!ENDED_FROM_OUTSIDE.has(details.reason)) send({ process: 'desktop-main', type, mechanism, value: goneValue(details, process.platform), frames: [] })
  }
  app.on('render-process-gone', (_e, _contents, details) => gone('RendererGone', 'render-process-gone', details))
  app.on('child-process-gone', (_e, details) => {
    // A GPU process that can't start (Linux without GPU access) only means software rendering: the app goes on.
    const softwareRendering = details.type === 'GPU' && details.reason === 'launch-failed'
    if (!softwareRendering && !goneIsNoise(details, quit.isQuitting)) gone(`${details.type}Gone`, 'child-process-gone', { ...details, name: details.serviceName ?? details.name })
  })
  return send
}
