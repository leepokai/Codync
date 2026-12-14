import { createContext } from 'react'

/**
 * Opens a web address beside the chat, in its bot's Browser tab (`browserTabFor` then `showPanelView`). Null where
 * there is no bot's panel to open it in (a plan's text, the trace): a link there only opens the system browser.
 */
export const OpenPreview = createContext<((address: string) => void) | null>(null)
