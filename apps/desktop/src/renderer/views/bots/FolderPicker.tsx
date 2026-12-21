import { Action, EntryForm, TextInput, ToggleAction } from '../../components/Primitives'
import { IconButton, SearchField, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { DialogButton, ModalHeader, SheetPage, useDismiss, usePresence } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useFolderPicker } from '../../store/use-folder-picker'
import { useTr } from '../../lib/use-language'
import { lastPathComponent } from './drafts'
import './folder-picker.css'

/** The computer is fixed by the bot being edited; never select a path on another host. */
export function FolderPicker({ start, onPick }: { start: string | null; onPick: (path: string) => void }) {
  const tr = useTr()
  const dismiss = useDismiss()
  const { store, mode, showRecent, listing, selected, setSelected, filter, setFilter,
    error, busy, saving, pathOpen, setPathOpen, input, setInput, online, open, confirm } = useFolderPicker(onPick)
  const presence = usePresence(pathOpen, 180)
  const recent = listing?.recent?.filter(item => `${item.path}`.toLocaleLowerCase().includes(filter.toLocaleLowerCase())) ?? []
  const dirs = listing?.dirs.filter(item => item.name.toLocaleLowerCase().includes(filter.toLocaleLowerCase())) ?? []
  const noRecent = mode === 'recent' && !busy && !listing?.recent?.length
  const browse = <Action className="workspace-row tw:w-full tw:flex tw:items-center tw:gap-2.5 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:text-left tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&.selected]:bg-field tw:[&.directory]:[padding-block:7px] tw:motion-reduce:[transition:none] workspace-browse tw:[border:1px_dashed_var(--stroke-strong)] tw:hover:[background:none] tw:hover:[border-color:rgba(var(--text-rgb),_0.3)]" disabled={saving} onClick={() => open(start)}><Icon name="folder" size={16} /><Text grow>{tr('Browse other folders')}</Text><Icon name="chevron.right" size={10} /></Action>
  return <SheetPage>
    <ModalHeader title="Choose workspace" />
    <div className="workspace-picker tw:flex tw:flex-col tw:gap-3 tw:[padding:0_22px_16px] tw:flex-1 tw:min-h-0 tw:overflow-auto tw:[&_>_*]:flex-none tw:[&_>_.workspace-list]:[flex:1_1_auto] tw:[&_>_.workspace-list]:min-h-24 tw:[&_>_.workspace-list]:overflow-y-auto tw:[&_>_.workspace-list]:[overscroll-behavior:contain] tw:[&_>_.workspace-list]:p-1 tw:[&_>_.workspace-list]:[border:1px_solid_var(--border)] tw:[&_>_.workspace-list]:[border-radius:var(--radius-m)]">
      <Text tone="secondary">{tr('Your bot will work in this folder.')}</Text>
      {/* Which computer the folders are on: a quiet line, the place the list below belongs to. */}
      <div className="workspace-computer tw:flex tw:items-center tw:gap-1.5 tw:text-text tw:[&_>_:last-child]:ml-auto"><Icon name="desktopcomputer" size={13} color="var(--secondary)" /><Text truncate weight="medium">{store.hello?.name ?? tr('Computer')}</Text><Text size="caption" tone="tertiary">{tr(online ? 'Connected' : 'Disconnected')}</Text></div>
      {noRecent && browse}
      {mode === 'browse' && <div className="workspace-navigation tw:flex tw:items-center tw:[gap:5px]">
        <IconButton title="Recent workspaces" icon="chevron.left" disabled={saving} onClick={showRecent} />
        <nav className="workspace-location tw:flex-1 tw:min-w-0 tw:flex tw:items-center tw:overflow-auto tw:gap-1 tw:[&_button]:text-secondary tw:[&_button]:whitespace-nowrap tw:[&_button]:[padding:5px] tw:[&_button]:[font-size:var(--text-caption)] tw:[&_button:last-child]:text-text" aria-label={tr('Folder path')}>{listing?.ancestors?.length ? listing.ancestors.map(ancestor => <Action key={ancestor.path} disabled={saving || busy} onClick={() => open(ancestor.path)}>{ancestor.name}</Action>) : <Text tone="secondary" truncate>{listing?.path || tr('Folders')}</Text>}</nav>
        <IconButton title="Parent folder" icon="arrow.up" disabled={busy || saving || listing?.parent == null} onClick={() => open(listing?.parent ?? null)} />
        <IconButton title="Enter folder path" icon="pencil" disabled={saving} onClick={() => { setInput(listing?.path ?? ''); setPathOpen(!pathOpen) }} />
      </div>}
      {presence.mounted && <EntryForm className={`workspace-path tw:flex tw:gap-2 tw:opacity-0 tw:[transform:translateY(-4px)] tw:[transition:opacity_180ms,_transform_180ms] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:none] tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:[&_input]:h-8 tw:[&_input]:py-0 tw:[&_input]:px-3 tw:[&_input]:[border:1px_solid_var(--stroke-strong)] tw:[&_input]:[border-radius:var(--radius-s)] tw:[&_input]:text-text tw:[&_input]:[font:inherit] tw:[&_input:focus]:[border-color:rgba(var(--text-rgb),_0.5)] tw:motion-reduce:[transition:none] ${presence.shown ? 'shown' : ''}`} onSubmit={e => { e.preventDefault(); if (input.trim() && !saving) open(input.trim()) }}>
        <TextInput aria-label={tr('Folder path')} placeholder={tr('Paste an absolute path')} value={input} onChange={e => setInput(e.target.value)} autoFocus />
        <IconButton title="Go to folder" icon="arrow.right" disabled={!input.trim() || saving} onClick={() => open(input.trim())} />
      </EntryForm>}
      {!noRecent && <>
        <SearchField value={filter} onChange={setFilter} prompt={mode === 'recent' ? 'Search recent workspaces' : 'Filter this folder'} />
        <Text tone="secondary" className="workspace-section-title tw:[font-size:var(--text-caption)] tw:mt-1 tw:font-medium tw:text-text">{tr(mode === 'recent' ? 'Recent workspaces' : 'Folders')}</Text>
        <div className="workspace-list tw:motion-reduce:[transition:none]" key={mode}>
          {busy ? <div className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center"><Spinner /></div> : mode === 'recent' ? <>
            {recent.map(item => <ToggleAction key={item.path} disabled={saving} className={`workspace-row tw:w-full tw:flex tw:items-center tw:gap-2.5 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:text-left tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&.selected]:bg-field tw:[&.directory]:[padding-block:7px] tw:motion-reduce:[transition:none] ${selected === item.path ? 'selected' : ''}`} pressed={selected === item.path} onClick={() => setSelected(item.path)}>
              <Icon name="folder" size={18} /><div className="workspace-row-label tw:flex tw:flex-col tw:gap-0.5 tw:min-w-0 tw:flex-1"><Text truncate>{lastPathComponent(item.path)}</Text><Text tone="secondary" truncate className="workspace-row-path tw:[font-size:var(--text-caption)] tw:text-tertiary">{item.path}</Text></div>
              {selected === item.path && <Icon name="checkmark" size={14} />}
            </ToggleAction>)}
            {!recent.length && <Text tone="secondary" className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center">{tr(filter ? 'No matching folders.' : 'Choose a folder to see it here next time.')}</Text>}
          </> : <>
            {dirs.map(dir => <Action key={dir.path} disabled={saving} className="workspace-row tw:w-full tw:flex tw:items-center tw:gap-2.5 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:text-left tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&.selected]:bg-field tw:[&.directory]:[padding-block:7px] tw:motion-reduce:[transition:none] directory" onClick={() => open(dir.path)}><Icon name={dir.isGit ? 'arrow.triangle.branch' : 'folder'} size={16} /><Text truncate grow>{dir.name}</Text><Icon name="chevron.right" size={10} /></Action>)}
            {listing && !dirs.length && <Text tone="secondary" className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center">{tr(filter ? 'No matching folders.' : 'No subfolders. You can use this folder.')}</Text>}
          </>}
        </div>
      </>}
      {error && <Text tone="danger" role="alert">{error}</Text>}
      {mode === 'recent' && !noRecent && browse}
    </div>
    {/* The folder it will use, then Cancel and the answer: a dialog's buttons, one row, each on its own fill. */}
    <div className="workspace-footer tw:flex tw:items-center tw:gap-2 tw:[padding:12px_20px_18px_22px]">
      <Text size="caption" tone="tertiary" truncate grow title={selected || undefined}>{selected || tr('Choose a folder')}</Text>
      <DialogButton onClick={dismiss}>{tr('Cancel')}</DialogButton>
      <DialogButton kind="prominent" onClick={() => void confirm()} disabled={!selected || busy || saving || !online}>{saving ? <Spinner color="currentColor" /> : tr('Use this folder')}</DialogButton>
    </div>
  </SheetPage>
}
