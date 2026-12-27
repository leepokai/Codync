import { Action } from '../../components/Primitives'
import { useState, type ReactElement } from 'react'
import { CardForm, CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, useContextMenu, type MenuItem } from '../../components/Menu'
import { ModalHeader } from '../../components/Overlay'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import type { MemoryFile, MemoryStore } from '../../store/memory-store'
import { MoreButton } from './MemoryEditors'
import { EditActions, FileText, useFileEdit, useMemoryFile } from './MemoryFileText'
import { NOTE_CAP, type NoteFolder, baseName } from './memory-edits'

/** The note a sheet shows. */
export interface FileTarget { name: string; shared: boolean }

type Items = ((file: { name: string; hash: string }) => MenuItem[]) | undefined

/** One layer's notes as a folder tree, one card row each: folders first and closed until opened, then files. */
export function NoteTree({ tree, open, items }: { tree: NoteFolder<MemoryFile>; open: (name: string) => void; items: Items }) {
  const tr = useTr()
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set())
  const toggle = (path: string) => {
    const next = new Set(opened)
    if (!next.delete(path)) next.add(path)
    setOpened(next)
  }
  const rows = (folder: NoteFolder<MemoryFile>, depth: number): ReactElement[] => [
    ...folder.folders.flatMap((f) => [
      <Action key={f.path} className="press memory-folder-row fade-in" style={{ paddingLeft: depth * 16 }} aria-expanded={opened.has(f.path)} onClick={() => toggle(f.path)}>
        <IconSlot width={12} tone="secondary"><Icon name={opened.has(f.path) ? 'chevron.down' : 'chevron.right'} size={9} weight="semibold" /></IconSlot>
        <Text weight="medium" truncate grow>{f.name}/</Text>
        <Text tone="tertiary" tabular>{f.count}</Text>
      </Action>,
      ...(opened.has(f.path) ? rows(f, depth + 1) : []),
    ]),
    ...folder.files.map((file) => <NoteRow key={file.name} file={file} depth={depth} open={() => open(file.name)} items={items} />),
  ]
  const all = rows(tree, 0)
  return <CardSection>
    {all.length ? all : <p className="memory-muted">{tr('Longer notes, one topic each. The bot reads one when its topic comes up.')}</p>}
  </CardSection>
}

function NoteRow({ file, depth, open, items }: { file: MemoryFile; depth: number; open: () => void; items: Items }) {
  const tr = useTr()
  const menu = useContextMenu()
  return <HStack align="flex-start" gap={8} className="memory-note-row fade-in">
    <Action className="press memory-content" style={{ paddingLeft: depth * 16 }} onClick={open} onContextMenu={items ? menu.onContextMenu : undefined}>
      <Text truncate>{baseName(file.name)}</Text>
      {file.description ? <Text size="caption" tone="secondary" lines={2}>{file.description}</Text> : null}
      {file.tokens > NOTE_CAP
        ? <Text size="caption" tone="attention">{tr('{tokens} tokens, over the recommended {cap}').replace('{tokens}', String(file.tokens)).replace('{cap}', String(NOTE_CAP))}</Text>
        : null}
    </Action>
    {items && <>
      <MoreButton items={() => items(file)} />
      <AnchoredMenu open={menu.open} point={menu.point} onClose={menu.close} items={() => items(file)} />
    </>}
  </HStack>
}

/** One note, whole: tap its text to edit it; its `⋯` renames it, shows its history or deletes it. */
export function MemoryFileSheet({ memory, target, items, hasNote, openNote }: {
  memory: MemoryStore
  target: FileTarget
  items: Items
  hasNote: (name: string) => boolean
  openNote: (name: string) => void
}) {
  const tr = useTr()
  const [detail, setDetail] = useMemoryFile(memory, target.shared, target.name)
  const edit = useFileEdit(memory, target.shared, target.name, detail, setDetail)
  const folder = target.name.slice(0, -baseName(target.name).length)
  const file = detail?.hash ? { name: target.name, hash: detail.hash } : null

  return <div className="memory-file-sheet">
    <ModalHeader title={baseName(target.name)} trailing={edit.draft ? <EditActions edit={edit} />
      : items && file ? <MoreButton items={() => items(file)} /> : null} />
    <CardForm>
      {memory.error ? <CardSection><p role="alert" className="memory-error">{tr(memory.error)}</p></CardSection> : null}
      <VStack gap={6}>
        {folder ? <Text size="caption" tone="tertiary">{folder}</Text> : null}
        <CardSection>
          {detail
            ? <FileText edit={edit} content={detail.content ?? ''} editable={!!items && detail.content !== null} empty="Deleted." hasNote={hasNote} openNote={openNote} />
            : <p className="memory-muted">{tr('Loading…')}</p>}
        </CardSection>
      </VStack>
    </CardForm>
  </div>
}
