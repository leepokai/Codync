import { app } from 'electron'
import { pageRecovery } from '../shared/renderer-recovery'
import { track } from './analytics'
import type { HostController } from './host-controller'

/** A window whose page crashed loads it again instead of staying blank (error-reports.ts reports the crash). */
export function registerRendererRecovery(host: HostController) {
  const onPageGone = pageRecovery((outcome) => {
    // The crash itself is reported apart.
    track(host, { event: 'window_recovery', outcome })
  })
  app.on('render-process-gone', (_e, contents, { reason }) => {
    if (!contents.isDestroyed()) onPageGone(contents, reason)
  })
}
