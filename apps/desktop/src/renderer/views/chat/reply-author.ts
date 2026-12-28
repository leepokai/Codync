import { createContext } from 'react'

/** The bot whose reply this is: in a group chat the member who wrote it, whose own chat a link opens beside
 * (`PanelOpener.browser`). */
export const ReplyAuthor = createContext<string | null>(null)
