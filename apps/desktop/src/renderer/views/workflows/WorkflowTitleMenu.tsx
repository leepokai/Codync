import { Action } from '../../components/Primitives'
import { useRef, useState } from 'react'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Menu'
import { Text } from '../../components/Text'
import type { AppLanguage } from '../../../shared/l10n'
import { useAppLanguage } from '../../lib/use-language'
import type { WorkflowVersion } from './workflow'

/** The shown workflow's title, whose menu holds its version history and actions. */
export function WorkflowTitleMenu({ title, versions, previewId, pinned, onRename, onDuplicate, onDelete, onPin, onLoadVersions, onPreview, onShowCurrent }: {
  title: string
  versions: WorkflowVersion[]
  previewId: string | null
  pinned: boolean
  onRename: () => void
  onDuplicate: () => void
  onDelete: () => void
  onPin: () => void
  onLoadVersions: () => void
  onPreview: (version: WorkflowVersion) => void
  onShowCurrent: () => void
}) {
  const language = useAppLanguage()
  const system = typeof navigator === 'undefined' ? 'en' : navigator.language
  const button = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  const items = (): MenuItem[] => [
    {
      title: 'Version history', icon: 'clock', beside: true,
      submenu: [
        { title: 'Current canvas', detail: 'In effect', detailBeside: true, selected: previewId === null, action: onShowCurrent },
        ...versions.map((version) => ({
          title: versionWhen(version.createdAt, language, system), verbatim: true, detail: versionKind(version.kind), detailBeside: true,
          selected: version.id === previewId, action: () => onPreview(version),
        })),
      ],
    },
    { title: 'Rename', icon: 'pencil', action: onRename },
    { title: 'Make a copy', icon: 'plus.square.on.square', action: onDuplicate },
    { title: pinned ? 'Unpin' : 'Pin', icon: pinned ? 'pin.slash' : 'pin', action: onPin },
    { title: 'Delete workflow', icon: 'trash', destructive: true, action: onDelete },
  ]
  return (
    <>
      <Action
        ref={button}
        type="button"
        className="workflow-title tw:flex tw:items-center tw:gap-1.5 tw:max-w-70 tw:min-w-0 tw:py-1 tw:px-2.5 tw:rounded-full tw:bg-transparent tw:text-inherit tw:[font:inherit] tw:[transition:background-color_var(--hover)] tw:[&_.truncate]:min-w-0"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (!open) onLoadVersions()
          setOpen(!open)
        }}
      >
        <Text weight="medium" truncate>{title}</Text>
        <Icon name="chevron.down" size={11} weight="semibold" color="var(--secondary)" />
      </Action>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={button} items={items} />
    </>
  )
}

function versionKind(kind: WorkflowVersion['kind']) {
  if (kind === 'run') return 'Before the run'
  if (kind === 'restore') return 'Before restoring'
  return 'Autosaved'
}

function versionWhen(at: number, language: AppLanguage, system: string) {
  const locale = language === 'zh' ? 'zh-CN' : language === 'zh-Hant' ? 'zh-TW' : language === 'system' ? system : language === 'en' ? undefined : language
  const date = new Date(at)
  const day = date.toLocaleDateString(locale, { month: 'long', day: 'numeric' })
  const time = date.toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
  return `${day} ${time}`
}
