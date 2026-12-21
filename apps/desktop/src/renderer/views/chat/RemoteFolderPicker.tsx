import { workspaceLocationStyle, workspacePickerStyle, workspaceRowStyle } from '../../styles/shared'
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
    <div className={workspacePickerStyle}>
      <div className="workspace-computer tw:flex tw:items-center tw:gap-1.5 tw:text-text tw:[&_>_:last-child]:ml-auto"><Icon name="desktopcomputer" size={13} color="var(--secondary)" /><Text truncate weight="medium">{computer}</Text></div>
      <div className="workspace-navigation tw:flex tw:items-center tw:[gap:5px]">
        <IconButton title="Parent folder" icon="arrow.up" disabled={at === null} onClick={() => setAt(at === null ? null : remoteParent(at, roots))} />
        <nav className={workspaceLocationStyle} aria-label={tr('Folder path')}><Text tone="secondary" truncate>{at ?? tr('Folders')}</Text></nav>
      </div>
      <div className="workspace-list tw:motion-reduce:[transition:none]" key={at ?? ''}>
        {folders === null ? <div className="workspace-empty tw:block tw:py-6 tw:px-3 tw:text-center"><Spinner /></div> : <>
          {folders.map((path) => <Action key={path} className={`${workspaceRowStyle} directory`} onClick={() => setAt(path)}><Icon name="folder" size={16} /><Text truncate grow>{at === null ? path : lastPathComponent(path)}</Text><Icon name="chevron.right" size={10} /></Action>)}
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
