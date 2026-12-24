import { useEffect, useRef, useState } from 'react'
import { artifactDraftKey, type Artifact } from '@shared/artifacts'
import type { ArtifactBoxToggle } from '@shared/analytics'
import { Icon } from '../../components/Icon'
import { usePresence } from '../../components/Overlay'
import { Action } from '../../components/Primitives'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { Composer } from '../chat/Composer'
import { useVoiceKeyUnfolds } from '../chat/voice-shortcut-keys'

/**
 * Whether the message box over an artifact shows, or the button it folds into: the button first, so the page shows
 * whole, unless a message to the artifact was left unsent. `artifact`: undefined while it loads, and for one which takes
 * no messages.
 */
export function useArtifactBox(artifact: Artifact | undefined) {
  const store = useStore()
  const [box, setBox] = useState<{ state: 'folded' | 'folding' | 'open'; by: ArtifactBoxToggle } | null>(null)
  const drafted = () => {
    const key = artifact ? artifactDraftKey(artifact) : ''
    return !!store.composerDrafts.get(key).trim() || store.draftFiles.get(key).length > 0
  }
  // Once, when the artifact is known: emptying that draft later doesn't fold the box under the caret.
  if (artifact && !box) setBox({ state: drafted() ? 'open' : 'folded', by: 'draft' })
  const { state = 'folded', by = 'draft' } = box ?? {}
  const open = !!artifact && state !== 'folded'
  const wasOpen = useRef(false)
  useEffect(() => {
    if (open === wasOpen.current) return
    wasOpen.current = open
    analytics.track({ event: 'artifact_box_toggled', open, by, draft: drafted() })
  }, [open])
  return {
    open,
    by,
    folding: state === 'folding',
    unfold: (how: 'button' | 'voice_key') => setBox({ state: 'open', by: how }),
    /** Folds once the box is ready to (`ArtifactBox.folding`). */
    fold: (how: 'button' | 'escape') => setBox({ state: 'folding', by: how }),
    folded: () => setBox({ state: 'folded', by }),
    stay: () => setBox({ state: 'open', by }),
    sent: () => setBox({ state: 'folded', by: 'sent' }),
  }
}

/**
 * The message box over an artifact, or the round button it folds into: one frosted shape at the page's bottom right that
 * grows out of the button and back into it, with the page running on behind it. Its draft and files stay with the artifact.
 */
export function ArtifactMessage({ botId, artifact, box }: { botId: string; artifact: Artifact; box: ReturnType<typeof useArtifactBox> }) {
  const tr = useTr()
  const { mounted, shown } = usePresence(box.open, 300, box.by !== 'draft')
  const button = useRef<HTMLButtonElement>(null)
  useVoiceKeyUnfolds(!box.open, () => box.unfold('voice_key'))
  const wasOpen = useRef(box.open)
  useEffect(() => {
    // The button takes the focus the box had, but not from a page the user went on to meanwhile.
    if (wasOpen.current && !box.open && document.activeElement?.tagName !== 'IFRAME') button.current?.focus({ preventScroll: true })
    wasOpen.current = box.open
  }, [box.open])
  const label = tr('Message about “{title}”').replace('{title}', artifact.title)
  return (
    <div className={shown ? 'artifact-message open' : 'artifact-message'}>
      {mounted ? (
        <div className="artifact-message-box" inert={!box.open}>
          <Composer botId={botId} about={{ artifact, placeholder: label, focus: box.open && box.by !== 'draft', folding: box.folding, fold: box.fold, folded: box.folded, stay: box.stay, sent: box.sent }} />
        </div>
      ) : null}
      <Action ref={button} className="artifact-message-button" title={label} aria-label={label} inert={box.open} onClick={() => box.unfold('button')}>
        <Icon name="text.bubble" size={18} weight="medium" />
      </Action>
    </div>
  )
}
