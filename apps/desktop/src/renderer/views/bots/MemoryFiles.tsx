import { useEffect, useState, type ReactElement } from 'react'
import { CardForm, CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { ModalHeader } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import type { MemoryFile, MemoryFileDetail, MemoryFiles, MemoryStore } from '../../store/memory-store'
import { relativeTime } from '../chat/chat-items'
import { useTr } from '../../lib/use-language'
import { MoreButton } from './MemoryEditors'

/** The note a sheet opens. */
export interface FileTarget { name: string; shared: boolean }

/** One layer's long-form notes, as rows under its entries: name, description, size and date, marked past a cap; each
 * opens to read, and its `⋯` holds what the user can do with it (`items`). */
export function fileRows(files: MemoryFiles, shared: boolean, open: (target: FileTarget) => void, items: ((file: MemoryFile) => MenuItem[]) | undefined, tr: (text: string) => string = (text) => text): ReactElement[] {
  const live = (shared ? files.yours : files.bot).files.filter((f) => !f.deleted)
  return [
    <p key="notes" className="memory-notes-header">{tr('Notes')}</p>,
    ...(live.length === 0 ? [<p key="notes-empty" className="memory-muted">{tr('Longer notes, one topic each. The bot reads one when its topic comes up.')}</p>] : []),
    ...live.map((file) => <HStack key={file.name} align="flex-start" gap={8} className="memory-note-row">
      <FileRow file={file} cap={files.cap} tr={tr} open={() => open({ name: file.name, shared })} />
      {items && <MoreButton items={() => items(file)} />}
    </HStack>),
  ]
}

function FileRow({ file, cap, tr, open }: { file: MemoryFile; cap: number; tr: (text: string) => string; open: () => void }) {
  const over = file.tokens > cap
  return <button className="press memory-content fade-in" onClick={open}>
    <strong><Icon name="doc.text" size={11} />{file.name}</strong>
    {file.description ? <span className="memory-muted">{file.description}</span> : null}
    <small className={over ? 'memory-attention' : undefined}>
      {tr('{tokens} tokens').replaceAll('{tokens}', () => String(file.tokens))}{over ? tr(', over the {cap} cap').replaceAll('{cap}', () => String(cap)) : ''} · {relativeTime.day(file.updatedAt, tr)}
    </small>
  </button>
}

/** One note, to read. */
export function MemoryFileSheet({ memory, target }: { memory: MemoryStore; target: FileTarget }) {
  const tr = useTr()
  const [detail, setDetail] = useState<MemoryFileDetail | null>(null)
  useEffect(() => { void memory.file(target.name, target.shared).then(setDetail) }, [memory, target])

  return <div className="memory-file-sheet">
    <ModalHeader title={target.name} />
    <CardForm>
      {memory.error ? <CardSection><p role="alert" className="memory-error">{memory.error}</p></CardSection> : null}
      {detail
        ? <CardSection footer={detail.path}><pre className="memory-file-text">{detail.content ?? tr('Deleted.')}</pre></CardSection>
        : <CardSection><p className="memory-muted">{tr('Loading…')}</p></CardSection>}
    </CardForm>
  </div>
}
