import type { BrowserWindow } from 'electron'
import type { AnalyticsEvent } from '../shared/analytics'
import { frameMinimum, pageBelowFloor, type Size } from '../shared/chat-layout'

/**
 * Keeps the chat window's page at its floor (chat-window.css): the window's minimum is a frame size, and on Windows and
 * Linux the frame and menu bar come on top of the page, or they cut the composer off (#476). The page reports its own
 * size, so this needs neither the window shown (a headless e2e sandbox never shows it, #1268) nor a guess at whether
 * the menu bar counts as content. A window at its minimum whose page is still below the floor (the chrome changed, as
 * a move to a display of another scale can do) gets its minimum measured again, and says so once per run.
 */
export function holdPageMinimum(win: BrowserWindow, track: (event: AnalyticsEvent) => void) {
  let reported = false
  const pageSize = () => win.webContents.executeJavaScript('[innerWidth, innerHeight]') as Promise<Size>
  const apply = async () => {
    const page = await pageSize()
    if (win.isDestroyed()) return
    const [frameWidth, frameHeight] = win.getSize()
    const [width, height] = frameMinimum([frameWidth, frameHeight], page)
    win.setMinimumSize(width, height)
  }
  const check = async () => {
    const [minWidth, minHeight] = win.getMinimumSize()
    const [width, height] = win.getSize()
    if (width > minWidth && height > minHeight) return
    if (!pageBelowFloor(await pageSize())) return
    if (!reported) track({ event: 'chat_window_page_short' })
    reported = true
    await apply()
  }
  // eslint-disable-next-line no-restricted-syntax -- a page that is reloading or gone has no size to read; the next load or resize measures again
  const run = (step: () => Promise<void>) => () => void step().catch(() => {})
  // The page has its size once it first paints; `show` again because Linux adds its frame when the window maps.
  win.on('ready-to-show', run(apply))
  win.on('show', run(apply))
  win.on('resize', run(check))
}
