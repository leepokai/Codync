import { createContext } from 'react'

/**
 * Opens a reply's link in a new Browser tab beside `botId`'s chat (`showAddress`, which refuses what `previewAddress`
 * refuses). Null where there is no panel to open it in (the trace, a plan's text): a link there only opens the browser.
 */
export const OpenPreview = createContext<((address: string, botId: string) => void) | null>(null)

/** The bot whose reply this is: in a group chat the member who wrote it, whose own chat a link opens beside. */
export const ReplyAuthor = createContext<string | null>(null)
