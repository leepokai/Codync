import { ipcMain, protocol, type WebContents } from 'electron'

/**
 * A shared PDF shown in the chat window (`docs/features/file-attachments.md`): served from `codync-preview://<file id>`,
 * an origin apart from the app's, kept in memory only while its sheet is open, and always typed as a PDF.
 */
export const PREVIEW_SCHEME = 'codync-preview'
const shown = new Map<string, Uint8Array>()

export const isPreviewURL = (url: string | undefined) => url?.startsWith(`${PREVIEW_SCHEME}:`) ?? false
export const previewing = () => shown.size > 0

export function registerPreviews() {
  protocol.handle(PREVIEW_SCHEME, (request) => {
    const pdf = shown.get(new URL(request.url).hostname)
    if (!pdf) return new Response('', { status: 404 })
    return new Response(pdf as Uint8Array<ArrayBuffer>, { headers: { 'content-type': 'application/pdf' } })
  })
  ipcMain.handle('previews:show', (e, id: string, pdf: Uint8Array) => {
    if (!/^[0-9a-f-]{36}$/.test(id) || !(pdf instanceof Uint8Array)) throw new Error('Invalid preview')
    forgetWithPage(e.sender)
    shown.set(id, pdf)
    return `${PREVIEW_SCHEME}://${id}`
  })
  ipcMain.handle('previews:hide', (_e, id: string) => void shown.delete(id))
}

const watched = new WeakSet<WebContents>()

/** A page that crashed or reloaded with a preview open never says it closed: its previews end with it. */
function forgetWithPage(contents: WebContents) {
  if (watched.has(contents)) return
  watched.add(contents)
  contents.on('did-navigate', () => shown.clear())
  contents.on('render-process-gone', () => shown.clear())
}
