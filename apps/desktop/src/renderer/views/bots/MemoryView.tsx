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
import { MemoryStore, authorLabel, type DreamFailure, type MemoryEditResult, type MemoryEntry } from '../../store/memory-store'
import { FormSheet } from '../marketplace/pieces'
import { relativeTime } from '../chat/chat-items'
import { MemoryInfoSheet, dreamsInfo, harnessInfo } from './MemoryInfoSheet'
import { type FileTarget, MemoryFileSheet, fileRows } from './MemoryFiles'
import { type Editing, FileEditor, LineEditor, MAIN, MoreButton, MoveEditor, NoteHistory, SourceMessage } from './MemoryEditors'
import { MemoryImportSheet } from './MemoryImportSheet'
import { canEditMemory, warningTexts } from './memory-edits'
import { DreamSettings, codyncRows, personRows } from './MemorySettings'
import './memory.css'

type Section = 'yours' | 'bot' | 'dreams' | 'harness'
/** What an info button explains. */
type Info = 'harness' | 'dreams'
/** A change to confirm first: forgetting a line, deleting a note. */
interface Confirm { title: string; message: string; action: string; change: () => Promise<MemoryEditResult> }
/** The switch whose turning on would leave the bot with both memories, its harness's own and Codync's: asked first. */
type BothOn = 'harnessMemory' | 'codyncMemory'
/** What the last change has to say under the layer's text: its warnings, a conflict, or why it failed. */
interface Notice { lines: string[]; error: boolean }

/** A bot's memory: what all your bots know about you, what this one knows, its dreams, and its harness's own notes when the user kept them on. The user changes the first two here (each line's and note's `⋯`, and the layer's own) or by telling the bot. */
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
  const notes = view?.files ? (shared ? view.files.yours : view.files.bot).files.filter((f) => !f.deleted) : []

  // What a change answered, under the layer's text: a line edit on a file that changed meanwhile was not made.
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
    if (renaming) change(() => memory.edit('renameMemoryFile', renaming.shared, { file: renaming.name, to: renaming.to.trim(), base: renaming.hash }))
  }
  const layerItems = (): MenuItem[] => [
    { title: 'Add a line', icon: 'plus', action: () => edit({ kind: 'line', shared, old: null }) },
    { title: 'New note', icon: 'doc.badge.plus', action: () => edit({ kind: 'file', shared, name: null }) },
    { title: 'Edit MEMORY.md', icon: 'pencil', action: () => edit({ kind: 'file', shared, name: MAIN }) },
    ...(shared ? [] : [{ title: 'Import from Claude Code', icon: 'square.and.arrow.down', divider: true, action: () => edit({ kind: 'import' }) }]),
  ]
  const entryItems = (entry: MemoryEntry): MenuItem[] => [
    { title: 'Edit', icon: 'pencil', action: () => edit({ kind: 'line', shared, old: entry.text }) },
    { title: 'Move to a note', icon: 'arrow.right.doc.on.clipboard', action: () => edit({ kind: 'move', shared, old: entry.text }) },
    ...(entry.source ? [{ title: 'Source message', icon: 'text.bubble', action: () => edit({ kind: 'source', entry }) }] : []),
    { title: 'Forget', icon: 'trash', destructive: true, divider: true, action: () => setConfirm({
      title: tr('Forget this?'), message: tr('No bot or dreaming will write it back.'), action: 'Forget',
      change: () => memory.edit('editMemoryLine', shared, { old: entry.text }),
    }) },
  ]
  const noteItems = (file: { name: string; hash: string }): MenuItem[] => [
    { title: 'Edit', icon: 'pencil', action: () => edit({ kind: 'file', shared, name: file.name }) },
    { title: 'Rename', icon: 'square.and.pencil', action: () => setRenaming({ shared, name: file.name, hash: file.hash, to: file.name }) },
    { title: 'History', icon: 'clock.arrow.circlepath', action: () => edit({ kind: 'history', shared, name: file.name }) },
    { title: 'Delete', icon: 'trash', destructive: true, divider: true, action: () => setConfirm({
      title: tr('Delete this note?'), message: tr('No bot or dreaming will write it back.'), action: 'Delete',
      change: () => memory.edit('deleteMemoryFile', shared, { file: file.name, base: file.hash }),
    }) },
  ]

  return <>
    <div className="memory-panel">
      <TabChoice label="Memory" selection={section} options={sections} onChange={(next) => {
        setSection(next)
        setNotice(null)
        // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
        if (next === 'harness') void memory.load()
      }} />
      <CardSection>
        {memory.error && <p role="alert" className="memory-error">{tr(memory.error)}</p>}
        {!view && !memory.error && <p className="memory-muted">{tr('Loading memory…')}</p>}
        {view && bot && section === 'yours' && <Switch on={bot.sharedMemory} onChange={(on) => host.setSharedMemory(bot, on)}>
          Use what your bots share
        </Switch>}
        {/* The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it. */}
        {view && bot && section === 'bot' && personRows(bot, host, tr)}
        {view && bot && section === 'bot' && (bot.harnessMemory !== null || bot.harnessMemoryShared) && <HStack gap={4}>
          <span>{own}</span>
          <IconButton title={tr("About {name}'s own memory").replaceAll('{name}', harness)} icon="info.circle" onClick={() => setInfo('harness')} />
          {bot.harnessMemory !== null
            // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
            ? <Switch on={bot.harnessMemory} onChange={(on) => on ? setBothOn('harnessMemory') : host.setHarnessMemory(bot, false)} label={own} className="memory-harness-switch" />
            : <Text tone="secondary" className="memory-harness-shared">{tr('Shared')}</Text>}
        </HStack>}
        {view && bot && section === 'bot' && codyncRows(bot, harness, host, tr, () => setBothOn('codyncMemory'))}
        {layer && [
          <div key="note" className="memory-layer-note">
            <p className="memory-muted">{tr(shared
              ? 'Your name, time zone, people and lasting preferences, shared by your bots. {used} of {cap} in use. Edit it here or tell the bot.'
              : 'What this bot learned about you. {used} of {cap} in use. Edit it here or tell the bot.')
              .replace('{used}', String(layer.used)).replace('{cap}', String(layer.cap))}</p>
            {edits && <MoreButton items={layerItems} />}
          </div>,
          ...(notice ? [<p key="notice" role="status" className={`fade-in ${notice.error ? 'memory-error' : 'memory-attention'}`}>{notice.lines.map((l) => tr(l)).join(' ')}</p>] : []),
          ...(layer.entries.length ? [] : [<div key="empty" className="memory-empty">
            <Icon name="brain" size={20} color="var(--tertiary)" />
            <span>{tr(section === 'yours' ? 'Nothing shared yet.' : 'Nothing yet. What this bot learns about you shows up here.')}</span>
          </div>]),
          ...layer.entries.map((entry) => <EntryRow key={entry.id} entry={entry} items={edits ? () => entryItems(entry) : undefined} />),
          ...(view?.files ? fileRows(view.files, shared, setFile, edits ? noteItems : undefined, tr) : []),
        ]}
        {view && section === 'dreams' && [
          <div key="note" className="memory-layer-note">
            <p className="memory-muted">{tr('Between chats the bot tidies its memory from your own words.')}</p>
            <IconButton title="About dreaming" icon="info.circle" onClick={() => setInfo('dreams')} />
          </div>,
          ...(bot ? [<DreamSettings key="settings" bot={bot} />] : []),
          ...(view.dreamFailure ? [<DreamFailureRow key="failure" failure={view.dreamFailure} />] : []),
          ...(view.dreams.length ? [] : [<div key="empty" className="memory-empty"><Icon name="moon" size={20} color="var(--tertiary)" /><span>{tr('No dreams yet.')}</span></div>]),
          ...view.dreams.map((dream) => <div className="memory-content fade-in" key={dream.id}>
            <strong>{relativeTime.day(dream.at, tr)}{dream.undone ? tr(' · undone') : ''}</strong>
            {dream.added.map((c) => <Text key={`a${c.id}`} tone="added" className="line-clamp memory-clamp" title={c.text}>+ {c.text}</Text>)}
            {dream.archived.map((c) => <Text key={`r${c.id}`} tone="removed" className="line-clamp memory-clamp" title={c.text}>− {c.text}</Text>)}
            {(dream.files ?? []).map((f) => <span key={`f${f.version}`} className="memory-muted">{tr('Added to {name}').replaceAll('{name}', () => f.name)}</span>)}
          </div>),
        ]}
        {view?.projectMemory && section === 'harness' && <div className="memory-content">
          <p className="memory-muted">{tr("Claude Code's own notes, read-only here.")}</p>
          <small className="memory-muted">{view.projectMemory.path}</small>
          {view.projectMemory.text
            ? <pre className="memory-history">{view.projectMemory.text}</pre>
            : <div className="memory-empty"><Icon name="brain" size={20} color="var(--tertiary)" /><span>{tr("Nothing yet. Claude Code's notes show up here once it saves some.")}</span></div>}
        </div>}
      </CardSection>
    </div>
    <Sheet open={file !== null} onClose={() => setFile(null)} width={640}>
      {file && <MemoryFileSheet memory={memory} target={file} />}
    </Sheet>
    <FormSheet open={editing !== null} onClose={() => setEditing(null)} width={editing?.kind === 'file' ? 640 : 520} height={editing?.kind === 'file' ? 760 : 600}>
      {editing?.kind === 'line' && <LineEditor memory={memory} shared={editing.shared} old={editing.old} onDone={finish} />}
      {editing?.kind === 'move' && <MoveEditor memory={memory} shared={editing.shared} old={editing.old} notes={notes} onDone={finish} />}
      {editing?.kind === 'file' && <FileEditor memory={memory} shared={editing.shared} name={editing.name} onDone={finish} />}
      {editing?.kind === 'history' && <NoteHistory memory={memory} shared={editing.shared} name={editing.name} onDone={finish} />}
      {editing?.kind === 'source' && editing.entry.source && <SourceMessage source={editing.entry.source} />}
      {editing?.kind === 'import' && <MemoryImportSheet memory={memory} rememberPerson={bot?.rememberPerson ?? true} />}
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
  return <div className="memory-content fade-in">
    <HStack gap={6}>
      <Icon name="exclamationmark.triangle" size={14} color="var(--attention)" />
      <Text tone="attention" weight="semibold">{tr('Dreaming failed')} · {relativeTime.day(failure.at, tr)}</Text>
    </HStack>
    <span className="memory-muted">{tr('Tried {count} times in a row. It tries again later; until then nothing new is remembered.')
      .replaceAll('{count}', () => String(failure.failures))}</span>
    <small className="memory-muted">{failure.error}</small>
  </div>
}

function EntryRow({ entry, items }: { entry: MemoryEntry; items?: () => MenuItem[] }) {
  const host = useStore()
  const tr = useTr()
  const archived = entry.state === 'archived'
  return <HStack align="flex-start" gap={8} className="memory-entry fade-in">
    <div className="memory-content">
      <strong className={archived ? 'memory-archived' : undefined}>{entry.pinned && <Icon name="pin.fill" size={10} color="var(--secondary)" />}<span className="line-clamp memory-clamp" title={entry.text}>{entry.text}</span></strong>
      <small>{authorLabel(entry, (id) => host.authorName(id))} · {relativeTime.day(entry.updatedAt, tr)}{archived ? tr(' · archived') : ''}</small>
    </div>
    {items && <MoreButton items={items} />}
  </HStack>
}
