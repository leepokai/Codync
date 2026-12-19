import type { BrowserWindow } from 'electron'
import type { AnalyticsEvent } from '../shared/analytics'
import { frameMinimum, pageBelowFloor, type Size } from '../shared/chat-layout.ts'

export type PageMinimumWindow = Pick<
  BrowserWindow,
  'isDestroyed' | 'isMinimized' | 'isFullScreen' | 'getSize' | 'getMinimumSize' | 'setMinimumSize' | 'setSize'
> & {
  webContents: Pick<BrowserWindow['webContents'], 'executeJavaScript'>
  on(event: 'ready-to-show' | 'show' | 'resize', listener: () => void): unknown
}

const sameSize = (a: Size, b: Size) => a[0] === b[0] && a[1] === b[1]

const validSize = (size: Size) =>
  Array.isArray(size) && Number.isFinite(size[0]) && Number.isFinite(size[1]) && size[0] > 0 && size[1] > 0

/**
 * Keeps the chat window's page at its floor (chat-window.css): the window's minimum is a frame size, and on Windows and
 * Linux the frame and menu bar come on top of the page, or they cut the composer off (#476). The page reports its own
 * size, so this needs neither the window shown (a headless e2e sandbox never shows it, #1268) nor a guess at whether
 * the menu bar counts as content. A window at its minimum whose page is still below the floor (the chrome changed, as
 * a move to a display of another scale can do) gets its minimum measured again, and says so once per run.
 */
export function holdPageMinimum(win: PageMinimumWindow, track: (event: AnalyticsEvent) => void) {
  let reported = false
  // After we grow the window to a new minimum, ignore resize callbacks at that grown frame that still report the
  // pre-growth page size while Chromium's async visual-properties update is in flight; any other frame measures anew.
  let pending: { frame: Size; page: Size } | null = null
  const pageSize = () => win.webContents.executeJavaScript('[innerWidth, innerHeight]') as Promise<Size>
  const skip = () => win.isDestroyed() || win.isMinimized() || win.isFullScreen()
  const measure = async (): Promise<{ frame: Size; page: Size } | null> => {
    for (let attempt = 0; attempt < 3; attempt++) {
      if (skip()) return null
      const before = win.getSize()
      const page = await pageSize()
      if (skip() || !validSize(page)) return null
      const after = win.getSize()
      if (after[0] === before[0] && after[1] === before[1]) return { frame: [after[0], after[1]], page }
    }
    return null
  }
  const applyFrame = (frame: Size, page: Size) => {
    const [width, height] = frameMinimum(frame, page)
    const [curMinWidth, curMinHeight] = win.getMinimumSize()
    if (width === curMinWidth && height === curMinHeight) return false
    win.setMinimumSize(width, height)
    if (frame[0] < width || frame[1] < height) {
      const grown: Size = [Math.max(frame[0], width), Math.max(frame[1], height)]
      pending = { frame: grown, page }
      win.setSize(grown[0], grown[1])
    }
    return true
  }
  const apply = async () => {
    pending = null
    const measured = await measure()
    if (measured) applyFrame(measured.frame, measured.page)
  }
  const check = async () => {
    if (skip()) return
    const [minWidth, minHeight] = win.getMinimumSize()
    const [width, height] = win.getSize()
    if (width > minWidth && height > minHeight) return
    const measured = await measure()
    if (!measured) return
    if (pending && sameSize(measured.frame, pending.frame) && sameSize(measured.page, pending.page)) return
    pending = null
    if (!pageBelowFloor(measured.page)) return
    if (applyFrame(measured.frame, measured.page) && !reported) {
      track({ event: 'chat_window_page_short' })
      reported = true
    }
  }
  // eslint-disable-next-line no-restricted-syntax -- a page that is reloading or gone has no size to read; the next show or resize measures again
  const run = (step: () => Promise<void>) => () => void step().catch(() => {})
  // The page has its size once it first paints; `show` again because Linux adds its frame when the window maps.
  win.on('ready-to-show', run(apply))
  win.on('show', run(apply))
  win.on('resize', run(check))
}
