import { useState } from 'react'
import { Icon } from '../../components/Icon'
import { Sheet } from '../../components/Overlay'
import { Action } from '../../components/Primitives'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { openBrowserLabel } from '../../lib/browser-state'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ComposerReveal } from '../chat/Composer'
import { BrowserView } from './BrowserView'
import '../chat/work.css'

/** The bot's browser while this chat or thread has it open, in one capsule above the message box: the site it is on, and
 * whether the user has it or is asked for. It opens the live view. */
export function BrowserCapsule({ id, name }: { id: string; name: string }) {
  const tr = useTr()
  const store = useStore()
  const open = store.openBrowser(id)
  const [viewing, setViewing] = useState(false)
  const label = open ? openBrowserLabel(open, tr) : null
  return (
    <>
      <ComposerReveal open={label !== null}>
        {label ? (
          <div className="work-capsule-slot">
            <HStack gap={2} className="work-capsule plain">
              <Action className="work-capsule-open" onClick={() => setViewing(true)} data-browser-capsule>
                <Icon name="globe" size={12} weight="medium" color="var(--secondary)" />
                <Text size="callout" tone="secondary" className="work-capsule-lead">{tr('Browser')} ·</Text>
                <Text size="callout" tone={label.needsYou ? 'attention' : 'text'} truncate>{label.text}</Text>
              </Action>
            </HStack>
          </div>
        ) : null}
      </ComposerReveal>
      <BrowserSheet id={id} name={name} open={viewing} onClose={() => setViewing(false)} />
    </>
  )
}

export function BrowserSheet({ id, name, open, onClose }: { id: string; name: string; open: boolean; onClose: () => void }) {
  return (
    <Sheet open={open} onClose={onClose} width="min(1160px, 92vw)" height="min(860px, 90vh)">
      {open ? <BrowserView id={id} name={name} /> : null}
    </Sheet>
  )
}
