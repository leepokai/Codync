import { useEffect, useRef, useState } from 'react'
import { Button, CardForm, CardSection, ChoiceList, IconButton, Spinner } from '../../components/Controls'
import { AnchoredMenu, type MenuItem } from '../../components/Menu'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { type MemoryEditResult, type MemoryEntry, type MemoryFile, type MemoryFileDetail, type MemoryStore, versionLabel } from '../../store/memory-store'
import { relativeTime } from '../chat/chat-items'
import { ErrorText, Field, useBusyAction } from '../marketplace/pieces'
import { NOTE_CAP, noteTokens } from './memory-edits'

/** `MEMORY.md`, the layer's facts as one file. */
export const MAIN = 'MEMORY.md'

/** What the memory screen's sheet is editing. `file`: a note (`name` null: a new one) or `MEMORY.md` whole. */
export type Editing =
  | { kind: 'line'; shared: boolean; old: string | null }
  | { kind: 'move'; shared: boolean; old: string }
  | { kind: 'file'; shared: boolean; name: string | null }
  | { kind: 'history'; shared: boolean; name: string }
  | { kind: 'source'; entry: MemoryEntry }
  | { kind: 'import' }

type Done = (result: MemoryEditResult) => void

/** The always-visible `⋯` that opens a row's or a heading's menu. */
export function MoreButton({ items }: { items: () => MenuItem[] }) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLButtonElement>(null)
  return <>
    <IconButton title="More" icon="ellipsis" size={24} buttonRef={ref} menuOpen={open} onClick={() => setOpen(true)} />
    <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={ref} items={items} />
  </>
}

/** A sheet's Save: a spinner while it saves. */
function SaveButton({ busy, disabled, onClick }: { busy: boolean; disabled: boolean; onClick: () => void }) {
  return busy ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={disabled} onClick={onClick} />
}

/** Adds a line to `MEMORY.md` (`old` null) or changes one. */
export function LineEditor({ memory, shared, old, onDone }: { memory: MemoryStore; shared: boolean; old: string | null; onDone: Done }) {
  const tr = useTr()
  const [text, setText] = useState(old ?? '')
  const { busy, error, run } = useBusyAction()
  const save = async () => {
    const result = await run('save', () => memory.edit('editMemoryLine', shared, old === null ? { new: text } : { old, new: text }))
    if (result) onDone(result)
  }
  return <SheetPage>
    <ModalHeader icon="brain" title={tr(old === null ? 'Add a line' : 'Edit line')}
      trailing={<SaveButton busy={busy !== null} disabled={!text.trim() || text === old} onClick={() => void save()} />} />
    <CardForm>
      <CardSection><Field value={text} onChange={setText} placeholder="One short fact" /></CardSection>
      {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
    </CardForm>
  </SheetPage>
}

/** Moves a line word for word to the end of a note, an existing one or a new one. */
export function MoveEditor({ memory, shared, old, notes, onDone }: { memory: MemoryStore; shared: boolean; old: string; notes: MemoryFile[]; onDone: Done }) {
  const tr = useTr()
  const [to, setTo] = useState('')
  const { busy, error, run } = useBusyAction()
  const save = async () => {
    const result = await run('move', () => memory.edit('editMemoryLine', shared, { old, to: to.trim() }))
    if (result) onDone(result)
  }
  return <SheetPage>
    <ModalHeader icon="arrow.right.doc.on.clipboard" title={tr('Move to a note')} subtitle={old}
      trailing={<SaveButton busy={busy !== null} disabled={!to.trim()} onClick={() => void save()} />} />
    <CardForm>
      <CardSection>
        <Field value={to} onChange={setTo} label="Note" placeholder="topic/name.md" mono />
      </CardSection>
      {notes.length ? <CardSection title="Notes">
        <ChoiceList selection={to} options={notes.map((n) => ({ id: n.name, label: n.name, detail: n.description }))} onChange={setTo} />
      </CardSection> : null}
      {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
    </CardForm>
  </SheetPage>
}

interface Draft { name: string; description: string; body: string; content: string }

/** A note's editor (name for a new one, description, body and its size), or `MEMORY.md` whole. A save is made over
 * what it loaded; when the file changed meanwhile the draft stays, beside the file as it is now. */
export function FileEditor({ memory, shared, name, onDone }: { memory: MemoryStore; shared: boolean; name: string | null; onDone: Done }) {
  const tr = useTr()
  const main = name === MAIN
  const [loaded, setLoaded] = useState<MemoryFileDetail | null>(null)
  const [draft, setDraft] = useState<Draft>({ name: '', description: '', body: '', content: '' })
  const [conflict, setConflict] = useState<{ content: string | null; hash: string | null } | null>(null)
  const { busy, error, run } = useBusyAction()
  const [reload, setReload] = useState(0)
  useEffect(() => {
    if (!name) return
    void memory.file(name, shared).then((detail) => {
      if (!detail) return
      setLoaded(detail)
      setDraft({ name, description: detail.description ?? '', body: detail.body ?? '', content: detail.content ?? '' })
      setConflict(null)
    })
  }, [memory, name, shared, reload])

  const set = (patch: Partial<Draft>) => setDraft({ ...draft, ...patch })
  const save = async (base: string | null) => {
    const file = name ?? draft.name.trim()
    const change = main ? { file, base, content: draft.content } : { file, base, description: draft.description, body: draft.body }
    const result = await run('save', () => memory.edit('saveMemoryFile', shared, change))
    if (!result) return
    if (result.conflict) setConflict(result.conflict)
    else onDone(result)
  }
  const tokens = noteTokens(draft.description, draft.body)
  const ready = !name || loaded !== null
  const incomplete = !main && (!draft.description.trim() || (!name && !draft.name.trim()))

  return <SheetPage>
    <ModalHeader icon={main ? 'brain' : 'doc.text'} title={main ? tr('Edit MEMORY.md') : name ?? tr('New note')}
      trailing={conflict ? null : <SaveButton busy={busy !== null} disabled={!ready || incomplete} onClick={() => void save(name ? loaded?.hash ?? null : null)} />} />
    <CardForm>
      {conflict ? <CardSection title="Changed meanwhile">
        <pre className="memory-file-text">{conflict.content ?? tr('Deleted.')}</pre>
        <HStack gap={8} justify="flex-end">
          <Button kind="secondary" onClick={() => setReload(reload + 1)}>Use theirs</Button>
          {busy ? <Spinner /> : <Button onClick={() => void save(conflict.hash)}>Save mine</Button>}
        </HStack>
      </CardSection> : null}
      {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      {!ready ? <CardSection><p className="memory-muted">{tr('Loading…')}</p></CardSection>
        : main ? <CardSection footer={loaded?.path}>
          <Field value={draft.content} onChange={(content) => set({ content })} label="MEMORY.md" lines={[12, 30]} mono />
        </CardSection>
        : <>
          {!name ? <CardSection>
            <Field value={draft.name} onChange={(next) => set({ name: next })} label="Name" placeholder="topic/name.md" mono />
          </CardSection> : null}
          <CardSection>
            <Field value={draft.description} onChange={(description) => set({ description })} label="Description" placeholder="When the bot should read it" />
          </CardSection>
          <CardSection footer={<Text size="caption" tone={tokens > NOTE_CAP ? 'attention' : 'secondary'} tabular>
            {tr('{count} / 2,000 tokens').replaceAll('{count}', () => tokens.toLocaleString())}
          </Text>}>
            <Field value={draft.body} onChange={(body) => set({ body })} label="Body" lines={[10, 28]} mono />
          </CardSection>
        </>}
    </CardForm>
  </SheetPage>
}

/** A note's recent versions, each but the current one to bring back. */
export function NoteHistory({ memory, shared, name, onDone }: { memory: MemoryStore; shared: boolean; name: string; onDone: Done }) {
  const host = useStore()
  const tr = useTr()
  const [detail, setDetail] = useState<MemoryFileDetail | null>(null)
  const { busy, error, run } = useBusyAction()
  useEffect(() => { void memory.file(name, shared).then(setDetail) }, [memory, name, shared])
  const restore = async (version: number) => {
    const result = await run(String(version), () => memory.edit('restoreMemoryFile', shared, { file: name, version }))
    if (result) onDone(result)
  }
  return <SheetPage>
    <ModalHeader icon="clock.arrow.circlepath" title={name} subtitle={tr('History')} />
    <CardForm>
      {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      {detail ? <CardSection>
        {detail.versions.map((version) => <HStack key={version.id} gap={8}>
          <VStack gap={2} grow>
            <Text>{versionLabel(version, (id) => host.authorName(id))}</Text>
            <Text size="caption" tone="secondary">{relativeTime.separator(version.at, tr)}</Text>
          </VStack>
          {busy === String(version.id) ? <Spinner />
            : version.content != null && version.content !== detail.content
              ? <IconButton title="Bring back this version" icon="arrow.uturn.backward" disabled={busy !== null} onClick={() => void restore(version.id)} />
              : null}
        </HStack>)}
      </CardSection> : <CardSection><p className="memory-muted">{tr('Loading…')}</p></CardSection>}
    </CardForm>
  </SheetPage>
}

/** The message a line was learned from. */
export function SourceMessage({ source }: { source: NonNullable<MemoryEntry['source']> }) {
  const tr = useTr()
  return <SheetPage>
    <ModalHeader icon="text.bubble" title={tr('Source message')} subtitle={relativeTime.separator(source.at, tr)} />
    <CardForm>
      <CardSection><pre className="memory-history">{source.text}</pre></CardSection>
    </CardForm>
  </SheetPage>
}
