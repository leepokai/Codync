import { useEffect, useRef, useState } from 'react'
import { fill } from '@shared/fill'
import type { SharedFile } from '@shared/models'
import { Button, Spinner } from '../../components/Controls'
import { IconButtonBase, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ScrollPage } from '../../components/PageFrame'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore, useStoreRef } from '../../store/context'
import { loadPreview, type Preview } from '../../store/file-preview'
import { byteCount, downloadAction, downloadDetail } from './file-card'

/** A shared PDF or text file, in a sheet. Its content is data: a PDF goes to the system's viewer, text is shown as typed. */
export function FilePreview({ entryId, file, open, close }: { entryId: string; file: SharedFile; open: boolean; close: () => void }) {
  return (
    <Sheet open={open} onClose={close} width={1040} height={800}>
      {open ? <PreviewPage entryId={entryId} file={file} /> : null}
    </Sheet>
  )
}

function PreviewPage({ entryId, file }: { entryId: string; file: SharedFile }) {
  const tr = useTr()
  const store = useStore()
  const storeRef = useStoreRef()
  const [preview, setPreview] = useState<Preview>({ kind: 'loading', received: 0 })
  const [attempt, setAttempt] = useState(0)
  // One event per opening, on how it first ended: a Retry isn't another opening.
  const reported = useRef(false)
  const shown = useRef(false)
  const state = store.fileDownloads.states.get(file.id)
  const busy = state?.kind === 'downloading'
  const online = store.connection.kind === 'online'

  useEffect(() => {
    // Coming back online loads again what failed; a file already on screen stays as it is when the connection drops.
    if (shown.current) return
    let gone = false
    const client = storeRef.client
    if (!client) {
      setPreview({ kind: 'failed', error: 'load', message: tr('Connect to this computer to preview the file.') })
      return
    }
    setPreview({ kind: 'loading', received: 0 })
    void loadPreview(client, entryId, file, () => gone, (received) => !gone && setPreview({ kind: 'loading', received })).then((result) => {
      if (!result || gone) return
      setPreview(result)
      shown.current = result.kind === 'pdf' || result.kind === 'text'
      if (result.kind === 'loading' || reported.current || !file.preview) return
      reported.current = true
      analytics.track(result.kind === 'failed'
        ? { event: 'file_preview_opened', kind: file.preview, outcome: 'failed', error: result.error }
        : { event: 'file_preview_opened', kind: file.preview, outcome: 'opened' })
    })
    return () => {
      gone = true
    }
    // A file's id names its bytes for good; `file` is a new object every render.
  }, [storeRef, entryId, file.id, attempt, online])

  const download = () => store.fileDownloads.toggle(store.client, entryId, file)
  return (
    <SheetPage>
      <ModalHeader title={file.name} trailing={<IconButtonBase title={downloadAction(state)} icon={busy ? 'xmark' : 'arrow.down.to.line'} size={28} onClick={download} />} />
      {state ? <Text as="div" size="caption2" tone={state.kind === 'failed' ? 'danger' : 'secondary'} role={state.kind === 'failed' ? 'alert' : 'status'} className="attachment-viewer-note">{downloadDetail(state, file)}</Text> : null}
      <div className="file-preview">
        {preview.kind === 'pdf' ? <PdfFrame fileId={file.id} bytes={preview.bytes} title={file.name} />
          : preview.kind === 'text' ? <ScrollPage as="pre" className="file-preview-text">{preview.text}</ScrollPage>
          : (
            <VStack align="center" gap={12} className="file-preview-status">
              {preview.kind === 'loading' ? <>
                <Spinner size={24} />
                <Text size="caption" tone="tertiary">{fill(tr('{received} of {size}'), { received: byteCount(preview.received), size: byteCount(file.size) })}</Text>
              </> : preview.error === 'load' ? <>
                <Text size="callout" weight="semibold">{tr("Couldn't open the file")}</Text>
                <Text size="caption" tone="danger" role="alert">{tr(preview.message)}</Text>
                <Button kind="secondary" onClick={() => setAttempt(attempt + 1)}>Retry</Button>
              </> : <>
                <Text size="callout" weight="semibold">{tr("Can't preview this file here")}</Text>
                <Button kind="secondary" onClick={download}>{downloadAction(state)}</Button>
              </>}
            </VStack>
          )}
      </div>
    </SheetPage>
  )
}

/** The PDF from an origin of its own (`main/previews.ts`), in the viewer Electron has built in. */
function PdfFrame({ fileId, bytes, title }: { fileId: string; bytes: Uint8Array; title: string }) {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    let gone = false
    void window.codync.previews.show(fileId, bytes).then((url) => !gone && setUrl(url))
    return () => {
      gone = true
      void window.codync.previews.hide(fileId)
    }
  }, [fileId, bytes])
  return url ? <iframe className="file-preview-pdf" src={`${url}#toolbar=0`} title={title} /> : null
}
