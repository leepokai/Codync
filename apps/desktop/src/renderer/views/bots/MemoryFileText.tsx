import { Action } from '../../components/Primitives'
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { IconButton } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import type { MemoryFileDetail, MemoryStore } from '../../store/memory-store'
import { ErrorText, Field, useBusyAction } from '../marketplace/pieces'
import { ConflictBox, SaveButton } from './MemoryEditors'
import { dropSaved, fileLines, warningTexts } from './memory-edits'

/** A memory file as it is now, read again whenever the memory is; and how to say what a save just wrote. */
export function useMemoryFile(memory: MemoryStore, shared: boolean, name: string) {
  const [detail, setDetail] = useState<MemoryFileDetail | null>(null)
  const { view } = memory
  useEffect(() => {
    let stale = false
    void memory.file(name, shared).then((next) => { if (next && !stale) setDetail(next) })
    return () => { stale = true }
  }, [memory, name, shared, view])
  return [detail, setDetail] as const
}

type SetDetail = ReturnType<typeof useMemoryFile>[1]

type Draft = { content: string; base: string | null }

/** Unsaved drafts, kept while their page is away: another tab or bot unmounts it. */
const drafts = new Map<string, Draft>()

/** Editing a file whole. A save is made over what the editing started from; when the file changed meanwhile the draft
 * stays, beside the file as it is now. */
export function useFileEdit(memory: MemoryStore, shared: boolean, name: string, detail: MemoryFileDetail | null, setDetail: SetDetail) {
  const key = `${memory.botId} ${shared} ${name}`
  const [draft, setShown] = useState(() => drafts.get(key) ?? null)
  const setDraft = (next: Draft | null) => {
    if (next) drafts.set(key, next)
    else drafts.delete(key)
    setShown(next)
  }
  const [conflict, setConflict] = useState<{ content: string | null; hash: string | null } | null>(null)
  const [warnings, setWarnings] = useState<string[]>([])
  const { busy, error, run } = useBusyAction()
  const open = (content: string | null, base: string | null) => {
    setDraft({ content: content ?? '', base })
    setConflict(null)
    setWarnings([])
  }
  const cancel = () => {
    setDraft(null)
    setConflict(null)
  }
  const save = async (base = draft?.base ?? null) => {
    if (!draft || busy) return
    const result = await run('save', () => memory.edit('saveMemoryFile', shared, { file: name, base, content: draft.content }))
    if (!result) return
    if (result.conflict) return setConflict(result.conflict)
    // What was saved shows at once, and the next edit is over it: the file is only read again after the memory is.
    const { content } = draft
    setDetail((d) => d && { ...d, content, hash: result.hash })
    dropSaved(drafts, key, draft)
    setShown(null)
    setConflict(null)
    setWarnings(warningTexts(result.warnings))
  }
  return {
    name, draft, conflict, warnings, error, busy: busy !== null, cancel, save,
    start: () => { if (detail) open(detail.content, detail.hash) },
    type: (content: string) => { if (draft) setDraft({ ...draft, content }) },
    useTheirs: () => { if (conflict) open(conflict.content, conflict.hash) },
  }
}

export type FileEdit = ReturnType<typeof useFileEdit>

/** What takes the pencil's place while editing. */
export function EditActions({ edit }: { edit: FileEdit }) {
  return <HStack gap={4}>
    <IconButton title="Cancel" icon="xmark" size={24} onClick={edit.cancel} />
    {edit.conflict ? null : <SaveButton busy={edit.busy} disabled={false} onClick={() => void edit.save()} />}
  </HStack>
}

/** A file's whole text: tap it to edit (where `editable`), tap a line's ` → note.md` to open that note. `empty` is what
 * a file with nothing in it says. */
export function FileText({ edit, content, editable, empty, hasNote, openNote }: {
  edit: FileEdit
  content: string
  editable: boolean
  empty: string
  hasNote: (name: string) => boolean
  openNote: (name: string) => void
}) {
  const tr = useTr()
  const box = useRef<HTMLDivElement>(null)
  const editing = edit.draft !== null
  useEffect(() => { if (editing) box.current?.querySelector('textarea')?.focus() }, [editing])
  const keys = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return
    const save = (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's'
    if (!save && e.key !== 'Escape') return
    e.preventDefault()
    e.stopPropagation()
    if (!save) edit.cancel()
    else if (!edit.conflict) void edit.save()
  }
  const tap = () => {
    // Selecting text to copy is not a tap.
    if (editable && !window.getSelection()?.toString()) edit.start()
  }
  return <VStack gap={8}>
    {edit.conflict ? <ConflictBox content={edit.conflict.content} busy={edit.busy} theirs={edit.useTheirs} mine={() => void edit.save(edit.conflict?.hash)} /> : null}
    {edit.error ? <ErrorText text={edit.error} /> : null}
    {edit.draft
      // `data-captures-keys`: Escape cancels the editing, not the sheet around it.
      ? <div ref={box} className="memory-editor tw:flex tw:flex-col tw:gap-2 tw:[&_>_textarea]:[field-sizing:content] fade-in" data-captures-keys onKeyDown={keys}>
        <Field value={edit.draft.content} onChange={edit.type} label={edit.name} lines={[12, 30]} mono readOnly={edit.busy} />
        <Text size="caption" tone="secondary">{tr('Lines you delete are forgotten: neither the bot nor dreaming writes them back.')}</Text>
      </div>
      : <div className={`memory-file-text tw:m-0 tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text tw:[font:var(--text-callout)/1.6_var(--mono)] tw:[&.editable]:[cursor:text] fade-in${editable ? ' editable' : ''}`} onClick={tap} tabIndex={editable ? 0 : undefined}
        onKeyDown={(e) => { if (e.key === 'Enter' && e.target === e.currentTarget) tap() }}>
        {content.trim() ? fileLines(content).map((line, i) => <div key={i} className={line.heading ? 'memory-line tw:[min-height:1.6em] tw:[&.heading]:font-bold heading' : 'memory-line tw:[min-height:1.6em] tw:[&.heading]:font-bold'}>
          {line.text}
          {line.link ? <> <NoteLink name={line.link} open={hasNote(line.link) ? openNote : undefined} /></> : null}
        </div>) : <Text tone="secondary">{tr(empty)}</Text>}
      </div>}
    {edit.warnings.length ? <p role="status" className="memory-attention tw:[color:var(--attention)] fade-in">{edit.warnings.map((w) => tr(w)).join(' ')}</p> : null}
  </VStack>
}

function NoteLink({ name, open }: { name: string; open?: (name: string) => void }) {
  if (!open) return <span className="memory-link tw:inline tw:p-0 tw:[font:inherit] tw:text-start tw:text-secondary tw:underline tw:[text-underline-offset:3px]">→ {name}</span>
  return <Action className="memory-link tw:inline tw:p-0 tw:[font:inherit] tw:text-start tw:text-secondary tw:underline tw:[text-underline-offset:3px] press" onClick={(e) => {
    e.stopPropagation()
    open(name)
  }}>→ {name}</Action>
}
