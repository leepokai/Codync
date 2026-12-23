import { Action } from '../../components/Primitives'
import { useCallback, useEffect, useRef, useState, type ComponentProps } from 'react'
import type { Artifact } from '@shared/artifacts'
import { DropdownMenu, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { PageFrame } from '../../components/PageFrame'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { MacChatButton } from '../chat/MacChatButton'
import { ArtifactMessage, useArtifactBox } from './ArtifactMessage'
import { ArtifactFrame, artifactShareItems, renameArtifact, TitleField, useCoveredPage } from './ArtifactParts'

/**
 * An artifact full size over its chat (Grok Bot's artifact view): close, its title (click to rename) and share on top, and a
 * message box for its bot over its end, folded into a button. It shows the newest version, so an artifact the bot changes
 * reloads here.
 * `kept`: left open, it comes back with its conversation, at once and without taking the focus (the arrows may be going
 * through the bot list).
 */
export function ArtifactView(props: { botId: string; artifactId: string; kept?: boolean; close: () => void }) {
  // Another one opened from the Library beside it takes its place at once, with a title, message box and focus of its own.
  const replaces = useRef(false)
  useEffect(() => { replaces.current = true }, [])
  return <OpenArtifact key={props.artifactId} {...props} replaces={replaces.current} />
}

function OpenArtifact({ botId, artifactId, kept = false, replaces, close }: ComponentProps<typeof ArtifactView> & { replaces: boolean }) {
  const tr = useTr()
  const store = useStore()
  const back = useRef<HTMLDivElement>(null)
  const focusLayer = useCallback(() => back.current?.focus({ preventScroll: true }), [])
  // Take focus when the artifact opens: Escape and Tab then act on the artifact, not on the chat it covers.
  const [cameBack] = useState(kept)
  const [atOnce] = useState(kept || replaces)
  useEffect(() => { if (!cameBack) focusLayer() }, [cameBack, focusLayer])
  const [error, setError] = useState<string | null>(null)
  const artifact = store.artifacts.byId.get(artifactId)
  const html = store.artifacts.html.get(artifactId)
  const failed = store.artifacts.failed.get(artifactId)
  const newest = artifact?.updatedAt
  useEffect(() => store.artifacts.load(store.client, botId, artifactId), [store, store.client, botId, artifactId, newest])
  useScreenViewed('artifact', artifactId)
  // A message here replies to the artifact's card, so its bot knows which artifact (`chat::replies`), from this chat even
  // when the card is in another chat of its bot's; one published without a card (in a workflow step) has nothing to reply to.
  const replying = artifact?.entryId ? artifact : undefined
  const box = useArtifactBox(replying)
  const [covered, cover] = useCoveredPage()
  return (
    <PageFrame ref={back} tabIndex={-1} className={atOnce ? 'artifact-layer' : 'artifact-layer fade-in'} onKeyDown={(e) => {
      // Escape folds the message box, then leaves the artifact. A sheet, dialog or menu opened on top runs its own Escape
      // first and prevents this one (Base UI stops the key), and typing fields keep Escape for themselves.
      if (e.key !== 'Escape' || e.defaultPrevented) return
      const target = e.target as HTMLElement | null
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) return
      e.stopPropagation()
      if (box.open) box.fold('escape')
      else close()
    }}
      header={<>
        <div className="top-chrome-row">
          <MacChatButton className="ringed" title="Close artifact" icon="xmark" direction={[-1, 0]} onClick={close} />
          <Spacer />
          {artifact ? (
            <DropdownMenu className="mac-chat-button ringed artifact-share" title={tr('Share artifact')} items={() => artifactShareItems(store, artifact, setError)}>
              <Icon name="square.and.arrow.up" size={16} weight="medium" />
            </DropdownMenu>
          ) : null}
        </div>
        {artifact ? <ArtifactTitle artifact={artifact} onError={setError} onDone={focusLayer} /> : null}
      </>}
      onComposerHeight={cover}
      composer={<>
        {error ? <Text as="div" size="caption" tone="danger" role="alert" className="artifact-error">{error}</Text> : null}
        {replying ? <ArtifactMessage botId={botId} artifact={replying} box={box} /> : null}
      </>}
    >
      <div className="artifact-body">
        {html ? (
          <ArtifactFrame id={artifactId} html={html} title={artifact?.title ?? ''} covered={covered} />
        ) : failed ? (
          <VStack gap={6} className="artifact-state">
            <Text size="body" weight="semibold">{tr("Couldn't open the artifact")}</Text>
            <Text size="caption" tone="secondary">{failed}</Text>
          </VStack>
        ) : (
          <div className="artifact-state">
            <Spinner size={18} />
          </div>
        )}
      </div>
    </PageFrame>
  )
}

/** The artifact's name in the top pill; clicking it edits the name in place. */
function ArtifactTitle({ artifact, onError, onDone }: { artifact: Artifact; onError: (message: string | null) => void; onDone: () => void }) {
  const tr = useTr()
  const store = useStore()
  const [editing, setEditing] = useState(false)
  // The name field holds the focus and goes away when the rename ends, saved or canceled with Escape. If the
  // focus then fell out of the artifact (the page body), take it back: the next Escape must still close the
  // artifact. Decide on the next frame, so a click into the message box or another control has taken its own
  // focus first; only a focus that is still on the page body falls back to the artifact.
  const wasEditing = useRef(false)
  useEffect(() => {
    const was = wasEditing.current
    wasEditing.current = editing
    if (!was || editing) return
    const frame = requestAnimationFrame(() => {
      if (!document.activeElement || document.activeElement === document.body) onDone()
    })
    return () => cancelAnimationFrame(frame)
  }, [editing, onDone])
  if (editing) {
    return (
      <TitleField
        initial={artifact.title}
        className="title-pill artifact-title-field"
        done={(title) => {
          setEditing(false)
          renameArtifact(store, artifact, title, onError)
        }}
      />
    )
  }
  return (
    <Action className="title-pill" title={tr('Rename artifact')} onClick={() => setEditing(true)}>
      <HStack as="span" gap={8}>
        <Icon name="chart.bar.doc.horizontal" size={16} color="var(--secondary)" />
        <Text size="body" weight="medium" tone="text" truncate>{artifact.title}</Text>
      </HStack>
    </Action>
  )
}
