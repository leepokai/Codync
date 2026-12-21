import { Action } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import { isImageName } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import type { OutgoingFile } from '../../store/outgoing-files'
import { attachmentSymbol } from './Attachments'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'

/**
 * A local attachment, shown before it is sent: images as a whole-image thumbnail with the
 * remove button in the corner, anything else (or an image that won't decode) as a name chip.
 */
export function ComposerAttachment({ file, remove }: { file: OutgoingFile; remove: () => void }) {
  const tr = useTr()
  const [url, setUrl] = useState<string | null>(null)
  const [broken, setBroken] = useState(false)

  useEffect(() => {
    if (!isImageName(file.name)) return
    const objectURL = URL.createObjectURL(new Blob([file.data as BlobPart]))
    setUrl(objectURL)
    return () => URL.revokeObjectURL(objectURL)
  }, [file])

  if (url && !broken) {
    return (
      <span className="attachment-tile tw:relative tw:w-20 tw:h-20 tw:flex-none tw:[border-radius:var(--radius-l)] tw:overflow-hidden tw:bg-surface tw:[&_img]:w-full tw:[&_img]:h-full tw:[&_img]:object-contain" aria-label={fill(tr('Image attachment: {name}'), { name: file.name })} title={file.name}>
        <img src={url} alt="" onError={() => setBroken(true)} />
        <Action className="press attachment-remove tw:absolute tw:top-1 tw:right-1 tw:w-5.5 tw:h-5.5 tw:flex tw:items-center tw:justify-center tw:rounded-full tw:[background:rgba(0,_0,_0,_0.75)]" aria-label={fill(tr('Remove {name}'), { name: file.name })} title={tr('Remove')} onClick={remove}>
          <Icon name="xmark" size={11} weight="bold" color="#fff" />
        </Action>
      </span>
    )
  }
  return (
    <span className="file-chip tw:flex tw:items-center tw:gap-1.5 tw:py-1.5 tw:px-2.5 tw:rounded-full tw:bg-surface tw:flex-none">
      <Icon name={attachmentSymbol(file.name)} size={10} color="var(--secondary)" />
      <Text size="footnote" tone="text" truncate className="file-chip-name tw:max-w-40">{file.name}</Text>
      <Action className="file-chip-remove tw:grid tw:[place-items:center] tw:w-6 tw:h-6 tw:[margin:-6px_-8px_-6px_-4px]" aria-label={fill(tr('Remove {name}'), { name: file.name })} title={tr('Remove')} onClick={remove}>
        <Icon name="xmark" size={10} weight="bold" color="var(--secondary)" />
      </Action>
    </span>
  )
}
