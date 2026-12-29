import { app, powerMonitor, webContents, type WebContents } from 'electron'
import type { CrashedPage } from '../shared/analytics'
import { pageRecovery, windowOf } from '../shared/renderer-recovery'
import { track } from './analytics'
import { AWAY_SECONDS } from './attention'
import type { HostController } from './host-controller'

const MEMORY_READ_MS = 60_000

/** When each page last loaded, and its memory as last read: a crashed page's process is gone by the time it's told. */
const pages = new WeakMap<WebContents, { loadedAt?: number; memoryMB?: number }>()

function readMemory() {
  // Windows says what the process holds; elsewhere only what is in RAM, so memory macOS compressed is left out.
  const byPid = new Map(app.getAppMetrics().map(({ pid, memory }) => [pid, memory.privateBytes ?? memory.workingSetSize]))
  for (const page of webContents.getAllWebContents()) {
    const kilobytes = byPid.get(page.getOSProcessId())
    if (kilobytes !== undefined) pages.set(page, { ...pages.get(page), memoryMB: Math.round(kilobytes / 1024) })
  }
}

function crashedPage(page: WebContents): CrashedPage {
  const { loadedAt, memoryMB } = pages.get(page) ?? {}
  return {
    window: windowOf(page.getURL()),
    minutes_up: loadedAt === undefined ? undefined : Math.floor((Date.now() - loadedAt) / 60_000),
    memory_mb: memoryMB,
    away: powerMonitor.getSystemIdleState(AWAY_SECONDS) !== 'active',
  }
}

/** A window whose page crashed loads it again instead of staying blank (error-reports.ts reports the crash). */
export function registerRendererRecovery(host: HostController) {
  const onPageGone = pageRecovery((outcome, crashed) => {
    // The crash itself is reported apart.
    track(host, { event: 'window_recovery', outcome, ...crashed })
  })
  app.on('web-contents-created', (_e, page) => {
    // The memory read before was the last page's, on another process.
    page.on('did-finish-load', () => pages.set(page, { loadedAt: Date.now() }))
  })
  setInterval(readMemory, MEMORY_READ_MS)
  app.on('render-process-gone', (_e, contents, { reason }) => {
    if (!contents.isDestroyed()) onPageGone(contents, reason, crashedPage(contents))
  })
}
