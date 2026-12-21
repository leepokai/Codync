import { CardSection, IconButton } from '../../components/Controls'
import type { MenuItem } from '../../components/Menu'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import type { MemoryFile, MemoryLayer, MemoryStore } from '../../store/memory-store'
import { EditActions, FileText, useFileEdit, useMemoryFile } from './MemoryFileText'
import { NoteTree } from './MemoryFiles'
import { noteTree } from './memory-edits'

/** `MEMORY.md`, the layer's facts as one file. */
const MAIN = 'MEMORY.md'

/** One layer of memory ("About you" or "This bot"): its whole `MEMORY.md`, then its notes. `editable` is false on a
 * host without the edit methods. */
export function MemoryLayerView({ memory, shared, layer, notes, editable, openNote, noteItems, newNote, importNotes }: {
  memory: MemoryStore
  shared: boolean
  layer: MemoryLayer
  /** null: a host that keeps no notes. */
  notes: MemoryFile[] | null
  editable: boolean
  openNote: (name: string) => void
  noteItems: (file: { name: string; hash: string }) => MenuItem[]
  newNote: () => void
  importNotes: () => void
}) {
  const tr = useTr()
  const [detail, setDetail] = useMemoryFile(memory, shared, MAIN)
  const edit = useFileEdit(memory, shared, MAIN, detail, setDetail)
  return <>
    <CardSection
      title={<HStack gap={6} align="baseline">
        <Text as="h3" size="body" weight="semibold" tone="text">{MAIN}</Text>
        <Text size="caption" tone="tertiary" tabular>{tr('{used} of {cap}').replace('{used}', String(layer.used)).replace('{cap}', String(layer.cap))}</Text>
      </HStack>}
      accessory={!editable ? null : edit.draft ? <EditActions edit={edit} /> : <HStack gap={4}>
        {shared ? null : <IconButton title="Import from Claude Code" icon="square.and.arrow.down" size={24} onClick={importNotes} />}
        <IconButton title="Edit" icon="pencil" size={24} disabled={!detail} onClick={edit.start} />
      </HStack>}>
      {detail
        ? <FileText edit={edit} content={detail.content ?? ''} editable={editable}
            empty={shared ? 'Nothing shared yet.' : 'Nothing yet. What this bot learns about the work shows up here.'}
            hasNote={(name) => !!notes?.some((n) => n.name === name)} openNote={openNote} />
        : <p className="memory-muted tw:text-secondary">{tr('Loading memory…')}</p>}
    </CardSection>
    {notes && <>
      <HStack gap={6} className="memory-notes-header tw:[&_h3]:m-0">
        <Text as="h3" size="body" weight="semibold" tone="text">{tr('Notes')}</Text>
        <Text size="caption" tone="tertiary" tabular grow>{notes.length}</Text>
        {editable && <IconButton title="New note" icon="plus" size={24} onClick={newNote} />}
      </HStack>
      <NoteTree tree={noteTree(notes)} open={openNote} items={editable ? noteItems : undefined} />
    </>}
  </>
}
