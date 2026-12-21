import { Action } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { DialogButton, ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { remoteParent } from '../../lib/bot-computers'
import { errorText } from '../../lib/error-text'
import { useTr } from '../../lib/use-language'
import type { BotComputersModel } from '../../store/bot-computers'
import { lastPathComponent } from '../bots/drafts'
import '../bots/folder-picker.css'

/**
 * A folder on another computer, inside the folders it granted the bot (`remoteBrowse`): the granted folders first,
 * then the folders in the one opened. The local `FolderPicker`'s look; that computer lists, this one only shows.
 */
export function RemoteFolderPicker({ model, computer, roots, onPick }: {
  model: BotComputersModel
  computer: string
  /** The folders that computer granted the bot. */
  roots: string[]
  onPick: (path: string) => void
}) {
  const tr = useTr()
  const dismiss = useDismiss()
  /** The folder open; null: the granted folders. */
  const [at, setAt] = useState<string | null>(null)
  const [folders, setFolders] = useState<string[] | null>(roots)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    if (at === null) {
      setFolders(roots)
      return
    }
    let shown = true
    setFolders(null)
    setError(null)
    model.browse(computer, at).then(
      (list) => { if (shown) setFolders(list) },
      (e: unknown) => { if (shown) { setError(errorText(e)); setFolders([]) } },
    )
    return () => { shown = false }
  }, [model, computer, at, roots])
  return <SheetPage>
    <ModalHeader title="Choose a folder" />
    <div className="workspace-picker tw:flex tw:flex-col tw:gap-3 tw:[padding:0_22px_16px] tw:flex-1 tw:min-h-0 tw:overflow-auto tw:[&_>_*]:flex-none tw:[&_>_.workspace-list]:[flex:1_1_auto] tw:[&_>_.workspace-list]:min-h-24 tw:[&_>_.workspace-list]:overflow-y-auto tw:[&_>_.workspace-list]:[overscroll-behavior:contain] tw:[&_>_.workspace-list]:p-1 tw:[&_>_.workspace-list]:[border:1px_solid_var(--border)] tw:[&_>_.workspace-list]:[border-radius:var(--radius-m)]">
      <div className="workspace-computer tw:flex tw:items-center tw:gap-1.5 tw:text-text tw:[&_>_:last-child]:ml-auto"><Icon name="desktopcomputer" size={13} color="var(--secondary)" /><Text truncate weight="medium">{computer}</Text></div>
      <div className="workspace-navigation tw:flex tw:items-center tw:[gap:5px]">
        <IconButton title="Parent folder" icon="arrow.up" disabled={at === null} onClick={() => setAt(at === null ? null : remoteParent(at, roots))} />
        <nav className="workspace-location tw:flex-1 tw:min-w-0 tw:flex tw:items-center tw:overflow-auto tw:gap-1 tw:[&_button]:text-secondary tw:[&_button]:whitespace-nowrap tw:[&_button]:[padding:5px] tw:[&_button]:[font-size:var(--text-caption)] tw:[&_button:last-child]:text-text" aria-label={tr('Folder path')}><Text tone="secondary" truncate>{at ?? tr('Folders')}</Text></nav>
      </div>
      <div className="workspace-list tw:motion-reduce:[transition:none]" key={at ?? ''}>
        {folders === null ? <div className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center"><Spinner /></div> : <>
          {folders.map((path) => <Action key={path} className="workspace-row tw:w-full tw:flex tw:items-center tw:gap-2.5 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:text-left tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&.selected]:bg-field tw:[&.directory]:[padding-block:7px] tw:motion-reduce:[transition:none] directory" onClick={() => setAt(path)}><Icon name="folder" size={16} /><Text truncate grow>{at === null ? path : lastPathComponent(path)}</Text><Icon name="chevron.right" size={10} /></Action>)}
          {at !== null && !folders.length && !error ? <Text tone="secondary" className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center">{tr('No subfolders. You can use this folder.')}</Text> : null}
        </>}
      </div>
      {error ? <Text tone="danger" role="alert">{error}</Text> : null}
    </div>
    <div className="workspace-footer tw:flex tw:items-center tw:gap-2 tw:[padding:12px_20px_18px_22px]">
      <Text size="caption" tone="tertiary" truncate grow title={at ?? undefined}>{at ? `${computer}:${at}` : tr('Choose a folder')}</Text>
      <DialogButton onClick={dismiss}>{tr('Cancel')}</DialogButton>
      <DialogButton kind="prominent" onClick={() => at && onPick(at)} disabled={!at}>{tr('Use this folder')}</DialogButton>
    </div>
  </SheetPage>
}
