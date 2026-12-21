import { useEffect, useRef, useState } from 'react'
import { Button, CardForm, CardSection, IconButton, Spinner } from '../../components/Controls'
import { AnchoredMenu, type MenuItem } from '../../components/Menu'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { type MemoryEditResult, type MemoryFileDetail, type MemoryStore, versionLabel } from '../../store/memory-store'
import { relativeTime } from '../chat/chat-items'
import { ErrorText, Field, useBusyAction } from '../marketplace/pieces'
import { NOTE_CAP, noteTokens } from './memory-edits'

/** What the memory screen's form sheet is doing. */
export type Editing =
  | { kind: 'new'; shared: boolean }
  | { kind: 'history'; shared: boolean; name: string }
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

/** Save: a spinner while it saves. */
export function SaveButton({ busy, disabled, onClick }: { busy: boolean; disabled: boolean; onClick: () => void }) {
  return busy ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={disabled} onClick={onClick} />
}

/** A memory file that changed while the user was editing it: how it is now, to take or to write over. */
export function ConflictBox({ content, busy, theirs, mine }: { content: string | null; busy: boolean; theirs: () => void; mine: () => void }) {
  const tr = useTr()
  return <VStack gap={8}>
    <Text weight="semibold">{tr('Changed meanwhile')}</Text>
    <pre className="memory-file-text tw:m-0 tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text tw:[font:var(--text-callout)/1.6_var(--mono)] tw:[&.editable]:[cursor:text]">{content ?? tr('Deleted.')}</pre>
    <HStack gap={8} justify="flex-end">
      <Button kind="secondary" onClick={theirs}>Use theirs</Button>
      {busy ? <Spinner /> : <Button onClick={mine}>Save mine</Button>}
    </HStack>
  </VStack>
}

/** A new note: its name, description, body and size. When one of that name exists, it shows, to keep or write over. */
export function NewNoteEditor({ memory, shared, onDone, onClose }: { memory: MemoryStore; shared: boolean; onDone: Done; onClose: () => void }) {
  const tr = useTr()
  const [draft, setDraft] = useState({ name: '', description: '', body: '' })
  const [conflict, setConflict] = useState<{ content: string | null; hash: string | null } | null>(null)
  const { busy, error, run } = useBusyAction()
  const set = (patch: Partial<typeof draft>) => setDraft({ ...draft, ...patch })
  const save = async (base: string | null) => {
    const change = { file: draft.name.trim(), base, description: draft.description, body: draft.body }
    const result = await run('save', () => memory.edit('saveMemoryFile', shared, change))
    if (!result) return
    if (result.conflict) setConflict(result.conflict)
    else onDone(result)
  }
  const tokens = noteTokens(draft.description, draft.body)
  const incomplete = !draft.name.trim() || !draft.description.trim()

  return <SheetPage>
    <ModalHeader icon="doc.text" title={tr('New note')}
      trailing={conflict ? null : <SaveButton busy={busy !== null} disabled={incomplete} onClick={() => void save(null)} />} />
    <CardForm>
      {conflict ? <CardSection><ConflictBox content={conflict.content} busy={busy !== null} theirs={onClose} mine={() => void save(conflict.hash)} /></CardSection> : null}
      {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      <CardSection>
        <Field value={draft.name} onChange={(name) => set({ name })} label="Name" placeholder="topic/name.md" mono />
      </CardSection>
      <CardSection>
        <Field value={draft.description} onChange={(description) => set({ description })} label="Description" placeholder="When the bot should read it" />
      </CardSection>
      <CardSection footer={<Text size="caption" tone={tokens > NOTE_CAP ? 'attention' : 'secondary'} tabular>
        {tr('{count} / 2,000 tokens').replaceAll('{count}', () => tokens.toLocaleString())}
      </Text>}>
        <Field value={draft.body} onChange={(body) => set({ body })} label="Body" lines={[10, 28]} mono />
      </CardSection>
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
      </CardSection> : <CardSection><p className="memory-muted tw:text-secondary">{tr('Loading…')}</p></CardSection>}
    </CardForm>
  </SheetPage>
}
