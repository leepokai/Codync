import { useEffect, useMemo, useState } from 'react'
import { CardSection, IconButton, Switch, TabChoice } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { Dialog, DialogField, Sheet } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { errorText } from '../../lib/error-text'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { analytics, useScreenViewed } from '../../store/analytics'
import { MemoryStore, type DreamFailure, type MemoryEditResult } from '../../store/memory-store'
import { FormSheet } from '../marketplace/pieces'
import { relativeTime } from '../chat/chat-items'
import { MemoryInfoSheet, dreamsInfo, harnessInfo } from './MemoryInfoSheet'
import { type FileTarget, MemoryFileSheet } from './MemoryFiles'
import { type Editing, NewNoteEditor, NoteHistory } from './MemoryEditors'
import { MemoryLayerView } from './MemoryLayer'
import { MemoryImportSheet } from './MemoryImportSheet'
import { canEditMemory, warningTexts } from './memory-edits'
import { DreamSettings, codyncRows, personRows } from './MemorySettings'
import './memory.css'

type Section = 'yours' | 'bot' | 'dreams' | 'harness'
/** What an info button explains. */
type Info = 'harness' | 'dreams'
/** A change to confirm first: deleting a note. */
interface Confirm { title: string; message: string; action: string; change: () => Promise<MemoryEditResult> }
/** The switch whose turning on would leave the bot with both memories, its harness's own and Codync's: asked first. */
type BothOn = 'harnessMemory' | 'codyncMemory'
/** What the last change has to say above the layer: its warnings, a conflict, or why it failed. */
interface Notice { lines: string[]; error: boolean }

/** A bot's memory: what all your bots know about you, what this one knows, its dreams, and its harness's own notes when the user kept them on. The user changes the first two here (their `MEMORY.md` and notes) or by telling the bot. */
export function MemoryCard({ botId }: { botId: string }) {
  const host = useStore()
  const tr = useTr()
  const memory = useModel(useMemo(() => new MemoryStore(botId, () => host.ready()), [botId, host]))
  useScreenViewed('memory')
  const bot = host.bots.get(botId)
  const edits = !host.mismatch && canEditMemory(host.hostVersion?.version)
  const [section, setSection] = useState<Section>('bot')
  const [file, setFile] = useState<FileTarget | null>(null)
  const [info, setInfo] = useState<Info | null>(null)
  const [editing, setEditing] = useState<Editing | null>(null)
  const [confirm, setConfirm] = useState<Confirm | null>(null)
  const [renaming, setRenaming] = useState<{ shared: boolean; name: string; hash: string; to: string } | null>(null)
  const [notice, setNotice] = useState<Notice | null>(null)
  const [bothOn, setBothOn] = useState<BothOn | null>(null)
  // Memory changes anywhere move the bot's `memoryRev`: fetch again.
  useEffect(() => { void memory.load() }, [memory, bot?.memoryRev, bot?.sharedMemory, bot?.harnessMemory])

  const view = memory.view
  // Claude Code's section goes when its memory is turned off (on another device too).
  useEffect(() => { if (section === 'harness' && view && !view.projectMemory) setSection('bot') }, [section, view])
  const harness = host.backendName(bot?.backend ?? 'claude')
  const own = tr("{name}'s own memory").replaceAll('{name}', harness)
  const sections: { id: Section; label: string }[] = [
    { id: 'yours', label: 'About you' }, { id: 'bot', label: 'This bot' }, { id: 'dreams', label: 'Dreams' },
    ...(view?.projectMemory ? [{ id: 'harness' as const, label: harness }] : []),
  ]
  const layer = section === 'yours' ? view?.yours : section === 'bot' ? view?.bot : undefined
  const shared = section === 'yours'
  const notesIn = (inShared: boolean) => view?.files ? (inShared ? view.files.yours : view.files.bot).files.filter((f) => !f.deleted) : null

  // What a change answered, above the layer: one made on a file that changed meanwhile was not made.
  const finish = (result: MemoryEditResult) => {
    setEditing(null)
    const lines = result.conflict ? ['This changed meanwhile, so nothing was saved. It shows as it is now.'] : warningTexts(result.warnings)
    setNotice(lines.length ? { lines, error: false } : null)
  }
  const change = (run: () => Promise<MemoryEditResult>) => {
    setNotice(null)
    run().then(finish, (e: unknown) => setNotice({ lines: [errorText(e)], error: true }))
  }
  const edit = (next: Editing) => {
    setNotice(null)
    setEditing(next)
  }
  const answerBothOn = (confirmed: boolean) => {
    analytics.track({ event: 'memory_both_on_answered', confirmed })
    if (!confirmed || !bot || !bothOn) return
    if (bothOn === 'harnessMemory') host.setHarnessMemory(bot, true)
    else host.setMemorySetting(bot, { codyncMemory: true })
  }
  const renamed = !!renaming?.to.trim() && renaming.to.trim() !== renaming.name
  const rename = () => {
    if (!renaming) return
    // The open note goes by its old name.
    setFile(null)
    change(() => memory.edit('renameMemoryFile', renaming.shared, { file: renaming.name, to: renaming.to.trim(), base: renaming.hash }))
  }
  const noteItems = (shared: boolean) => (note: { name: string; hash: string }): MenuItem[] => [
    { title: 'Rename', icon: 'square.and.pencil', action: () => setRenaming({ shared, name: note.name, hash: note.hash, to: note.name }) },
    { title: 'History', icon: 'clock.arrow.circlepath', action: () => edit({ kind: 'history', shared, name: note.name }) },
    { title: 'Delete', icon: 'trash', destructive: true, divider: true, action: () => setConfirm({
      title: tr('Delete this note?'), message: tr('No bot or dreaming will write it back.'), action: 'Delete',
      change: () => {
        setFile(null)
        return memory.edit('deleteMemoryFile', shared, { file: note.name, base: note.hash })
      },
    }) },
  ]
  // The tab's switches, one card above its memory.
  const switches = !view || !bot ? [] : section === 'yours' ? [
    ...personRows(bot, host, tr),
    <Switch key="shared" on={bot.sharedMemory} onChange={(on) => host.setSharedMemory(bot, on)}>Use what your bots share</Switch>,
  ] : section === 'bot' ? [
    // The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it.
    ...(bot.harnessMemory !== null || bot.harnessMemoryShared ? [<HStack key="harness" gap={4}>
      <span>{own}</span>
      <IconButton title={tr("About {name}'s own memory").replaceAll('{name}', harness)} icon="info.circle" onClick={() => setInfo('harness')} />
      {bot.harnessMemory !== null
        // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
        ? <Switch on={bot.harnessMemory} onChange={(on) => on ? setBothOn('harnessMemory') : host.setHarnessMemory(bot, false)} label={own} className="memory-harness-switch" />
        : <Text tone="secondary" className="memory-harness-shared tw:flex-1 tw:text-end">{tr('Shared')}</Text>}
    </HStack>] : []),
    ...codyncRows(bot, harness, host, tr, () => setBothOn('codyncMemory')),
  ] : []

  return <>
    <div className="memory-panel tw:flex tw:flex-col tw:gap-2.5 tw:[&_>_.tab-choice]:flex-wrap">
      <TabChoice label="Memory" selection={section} options={sections} onChange={(next) => {
        setSection(next)
        setNotice(null)
        // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
        if (next === 'harness') void memory.load()
      }} />
      {memory.error && <CardSection><p role="alert" className="memory-error tw:text-danger tw:whitespace-pre-wrap">{tr(memory.error)}</p></CardSection>}
      {!view && !memory.error && <CardSection><p className="memory-muted tw:text-secondary">{tr('Loading memory…')}</p></CardSection>}
      {switches.length > 0 && <CardSection>{switches}</CardSection>}
      {notice && layer && <p role="status" className={`fade-in ${notice.error ? 'memory-error tw:text-danger tw:whitespace-pre-wrap' : 'memory-attention tw:[color:var(--attention)]'}`}>{notice.lines.map((l) => tr(l)).join(' ')}</p>}
      {layer && <MemoryLayerView key={`${botId} ${section}`} memory={memory} shared={shared} layer={layer} notes={notesIn(shared)} editable={edits}
        openNote={(name) => setFile({ name, shared })} noteItems={noteItems(shared)}
        newNote={() => edit({ kind: 'new', shared })} importNotes={() => edit({ kind: 'import' })} />}
      {view && (section === 'dreams' || section === 'harness') && <CardSection>
        {view && section === 'dreams' && [
          <div key="note" className="memory-layer-note tw:flex tw:items-start tw:gap-2 tw:[&_>_p]:flex-1 tw:[&_>_p]:min-w-0">
            <p className="memory-muted tw:text-secondary">{tr('Between chats the bot tidies its memory from your own words.')}</p>
            <IconButton title="About dreaming" icon="info.circle" onClick={() => setInfo('dreams')} />
          </div>,
          ...(bot ? [<DreamSettings key="settings" bot={bot} />] : []),
          ...(view.dreamFailure ? [<DreamFailureRow key="failure" failure={view.dreamFailure} />] : []),
          ...(view.dreams.length ? [] : [<div key="empty" className="memory-empty tw:flex tw:flex-col tw:items-center tw:gap-2 tw:py-4.5 tw:px-3 tw:text-center tw:text-secondary tw:[line-height:1.45]"><Icon name="moon" size={20} color="var(--tertiary)" /><span>{tr('No dreams yet.')}</span></div>]),
          ...view.dreams.map((dream) => <div className="memory-content tw:flex tw:flex-col tw:gap-1 tw:flex-1 tw:min-w-0 tw:text-left tw:[&_strong]:flex tw:[&_strong]:items-center tw:[&_strong]:gap-1.5 tw:[&_strong]:font-medium tw:[&_strong]:wrap-anywhere tw:[&_span]:whitespace-pre-wrap tw:[&_span]:wrap-anywhere tw:[&_small]:text-secondary fade-in" key={dream.id}>
            <strong>{relativeTime.day(dream.at, tr)}{dream.undone ? tr(' · undone') : ''}</strong>
            {dream.added.map((c) => <Text key={`a${c.id}`} tone="added" className="line-clamp memory-clamp" title={c.text}>+ {c.text}</Text>)}
            {dream.archived.map((c) => <Text key={`r${c.id}`} tone="removed" className="line-clamp memory-clamp" title={c.text}>− {c.text}</Text>)}
            {(dream.files ?? []).map((f) => <span key={`f${f.version}`} className="memory-muted tw:text-secondary">{tr('Added to {name}').replaceAll('{name}', () => f.name)}</span>)}
          </div>),
        ]}
        {view?.projectMemory && section === 'harness' && <div className="memory-content tw:flex tw:flex-col tw:gap-1 tw:flex-1 tw:min-w-0 tw:text-left tw:[&_strong]:flex tw:[&_strong]:items-center tw:[&_strong]:gap-1.5 tw:[&_strong]:font-medium tw:[&_strong]:wrap-anywhere tw:[&_span]:whitespace-pre-wrap tw:[&_span]:wrap-anywhere tw:[&_small]:text-secondary">
          <p className="memory-muted tw:text-secondary">{tr("Claude Code's own notes, read-only here.")}</p>
          <small className="memory-muted tw:text-secondary">{view.projectMemory.path}</small>
          {view.projectMemory.text
            ? <pre className="memory-history tw:whitespace-pre-wrap tw:wrap-anywhere tw:[font:inherit] tw:select-text tw:m-0">{view.projectMemory.text}</pre>
            : <div className="memory-empty tw:flex tw:flex-col tw:items-center tw:gap-2 tw:py-4.5 tw:px-3 tw:text-center tw:text-secondary tw:[line-height:1.45]"><Icon name="brain" size={20} color="var(--tertiary)" /><span>{tr("Nothing yet. Claude Code's notes show up here once it saves some.")}</span></div>}
        </div>}
      </CardSection>}
    </div>
    <Sheet open={file !== null} onClose={() => setFile(null)} width={640}>
      {file && <MemoryFileSheet key={`${file.shared} ${file.name}`} memory={memory} target={file}
        items={edits ? noteItems(file.shared) : undefined}
        hasNote={(name) => !!notesIn(file.shared)?.some((n) => n.name === name)}
        openNote={(name) => setFile({ name, shared: file.shared })} />}
    </Sheet>
    <FormSheet open={editing !== null} onClose={() => setEditing(null)} width={editing?.kind === 'new' ? 640 : 520} height={editing?.kind === 'new' ? 760 : 600}>
      {editing?.kind === 'new' && <NewNoteEditor memory={memory} shared={editing.shared} onDone={finish} onClose={() => setEditing(null)} />}
      {editing?.kind === 'history' && <NoteHistory memory={memory} shared={editing.shared} name={editing.name} onDone={finish} />}
      {editing?.kind === 'import' && <MemoryImportSheet memory={memory} rememberPerson={bot?.rememberingPerson ?? true} />}
    </FormSheet>
    <Dialog open={confirm !== null} title={confirm?.title ?? ''} message={confirm?.message}
      actions={confirm ? [{ title: confirm.action, destructive: true, action: () => change(confirm.change) }] : []} onClose={() => setConfirm(null)} />
    <Dialog open={bothOn !== null}
      title={bothOn === 'codyncMemory' ? tr("Turn on Codync's memory?") : tr("Turn on {name}'s own memory?").replaceAll('{name}', () => harness)}
      message={`${tr('The bot may remember things twice, the two memories can disagree, and both take up room in its context.')} ${tr("Editing or forgetting something in Codync doesn't reach {name}'s own memory.").replaceAll('{name}', () => harness)}`}
      actions={[{ title: 'Turn on', action: () => answerBothOn(true) }]} onCancel={() => answerBothOn(false)} onClose={() => setBothOn(null)} />
    <Dialog open={renaming !== null} title={tr('Rename')} message={renaming?.name}
      actions={[{ title: 'Rename', disabled: !renamed, action: rename }]} onClose={() => setRenaming(null)}>
      {renaming && <DialogField value={renaming.to} onChange={(to) => setRenaming({ ...renaming, to })} placeholder="topic/name.md" label={tr('Name')}
        onSubmit={() => {
          if (!renamed) return
          setRenaming(null)
          rename()
        }} />}
    </Dialog>
    <FormSheet open={info !== null} onClose={() => setInfo(null)} height={560}>
      {info === 'harness' && <MemoryInfoSheet icon="brain" title={own}
        points={harnessInfo(harness, bot?.harnessMemoryShared ? 'shared' : bot?.backend === 'claude' ? 'readable' : 'hidden', tr)} />}
      {info === 'dreams' && <MemoryInfoSheet icon="moon" title="Dreaming" points={dreamsInfo} />}
    </FormSheet>
  </>
}

/** The last dream run's failure, until a run succeeds: when, how many in a row, and the agent's error. */
function DreamFailureRow({ failure }: { failure: DreamFailure }) {
  const tr = useTr()
  return <div className="memory-content tw:flex tw:flex-col tw:gap-1 tw:flex-1 tw:min-w-0 tw:text-left tw:[&_strong]:flex tw:[&_strong]:items-center tw:[&_strong]:gap-1.5 tw:[&_strong]:font-medium tw:[&_strong]:wrap-anywhere tw:[&_span]:whitespace-pre-wrap tw:[&_span]:wrap-anywhere tw:[&_small]:text-secondary fade-in">
    <HStack gap={6}>
      <Icon name="exclamationmark.triangle" size={14} color="var(--attention)" />
      <Text tone="attention" weight="semibold">{tr('Dreaming failed')} · {relativeTime.day(failure.at, tr)}</Text>
    </HStack>
    <span className="memory-muted tw:text-secondary">{tr('Tried {count} times in a row. It tries again later; until then nothing new is remembered.')
      .replaceAll('{count}', () => String(failure.failures))}</span>
    <small className="memory-muted tw:text-secondary">{failure.error}</small>
  </div>
}
