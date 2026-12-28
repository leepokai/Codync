import { detailMinWidth, frameInset, railWidth, sidebarMinWidth } from '../../shared/chat-layout.ts'

/** The widest the list beside the rail goes in a window `windowWidth` wide: what leaves the page its least, up to 420. */
export const sidebarMax = (windowWidth: number) => Math.max(sidebarMinWidth, Math.min(420, windowWidth - railWidth - frameInset - detailMinWidth))

/** The list's width in a window `windowWidth` wide: the width the user chose (`wanted`), as far as the window has room.
 * Only shown: the choice stays as it was, so the list gets it back once the window does. */
export const fitSidebar = (wanted: number, windowWidth: number) => Math.min(wanted, sidebarMax(windowWidth))
