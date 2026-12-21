import { Action } from '../../components/Primitives'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { Artifact } from '@shared/artifacts'
import { DropdownMenu, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { Composer } from '../chat/Composer'
import { MacChatButton } from '../chat/MacChatButton'
import { ArtifactFrame, artifactShareItems, renameArtifact, TitleField } from './ArtifactParts'

/**
 * An artifact full size over its chat (Grok Bot's artifact view): close, its title (click to rename) and share on top, and a
 * message box for its bot at the bottom. It shows the newest version, so an artifact the bot changes reloads here.
 * `kept`: left open, it comes back with its conversation, at once and without taking the focus (the arrows may be going
 * through the bot list).
 */
export function ArtifactView({ botId, artifactId, kept = false, close }: { botId: string; artifactId: string; kept?: boolean; close: () => void }) {
  const tr = useTr()
  const store = useStore()
  const back = useRef<HTMLDivElement>(null)
  const focusLayer = useCallback(() => back.current?.focus({ preventScroll: true }), [])
  // Take focus when the artifact opens: Escape and Tab then act on the artifact, not on the chat it covers.
  const [cameBack] = useState(kept)
  useEffect(() => { if (!cameBack) focusLayer() }, [cameBack, focusLayer])
  const [error, setError] = useState<string | null>(null)
  const artifact = store.artifacts.byId.get(artifactId)
  const html = store.artifacts.html.get(artifactId)
  const failed = store.artifacts.failed.get(artifactId)
  const newest = artifact?.updatedAt
  useEffect(() => store.artifacts.load(store.client, botId, artifactId), [store, store.client, botId, artifactId, newest])
  useScreenViewed('artifact', artifactId)
  return (
    <div ref={back} tabIndex={-1} className={cameBack ? 'artifact-layer tw:absolute tw:inset-0 tw:z-7 tw:flex tw:flex-col tw:bg-background tw:[&_>_.composer-dock]:relative' : 'artifact-layer tw:absolute tw:inset-0 tw:z-7 tw:flex tw:flex-col tw:bg-background tw:[&_>_.composer-dock]:relative fade-in'} onKeyDown={(e) => {
      // Escape leaves the artifact. A sheet, dialog or menu opened on top runs its own Escape first and
      // prevents this one (Base UI stops the key), and typing fields keep Escape for themselves.
      if (e.key !== 'Escape' || e.defaultPrevented) return
      const target = e.target as HTMLElement | null
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) return
      e.stopPropagation()
      close()
    }}>
      <div className="top-chrome tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:z-5 tw:[padding:10px_16px_14px] tw:grid tw:[place-items:center] tw:pointer-events-none tw:[&_>_*]:[grid-area:1_/_1] tw:[&_>_.thread-plan-lines]:relative tw:[&_>_.thread-plan-lines]:[grid-area:2_/_1] tw:[&_>_.thread-plan-lines]:[max-width:min(100%,_520px)] tw:[&_>_.thread-plan-lines]:pointer-events-auto">
        <div className="scroll-edge top top-fade tw:absolute tw:[inset:0_0_-32px]" />
        <div className="top-chrome-row tw:flex tw:w-full tw:items-center tw:gap-2 tw:[&_>_*]:pointer-events-auto">
          <MacChatButton className="ringed" title="Close artifact" icon="xmark" direction={[-1, 0]} onClick={close} />
          <Spacer />
          {artifact ? (
            <DropdownMenu className="mac-chat-button tw:rounded-full tw:[background:var(--chat-button)] tw:text-secondary tw:grid tw:[place-items:center] tw:flex-none tw:relative tw:overflow-hidden tw:[transition:transform_var(--morph),_color_var(--hover)] tw:[&_>_*]:[transition:translate_var(--morph)] tw:hover:text-text tw:[&:hover_>_*]:[translate:calc(var(--dx)_*_1px)_calc(var(--dy)_*_1px)] tw:active:[transform:scale(0.94)] tw:active:[transition:transform_var(--press)] tw:[&:active_>_*]:[translate:calc(var(--dx)_*_1.5px)_calc(var(--dy)_*_1.5px)] tw:[&.ringed]:bg-background tw:[&.ringed]:text-text tw:[&.ringed]:[box-shadow:0_0_0_1px_var(--chrome-stroke),_0_1px_2px_rgba(0,_0,_0,_0.04)] tw:motion-reduce:[&:hover_>_*]:[translate:none] tw:motion-reduce:[&:active_>_*]:[translate:none] tw:motion-reduce:active:[transform:none] ringed artifact-share tw:w-8 tw:h-8" title={tr('Share artifact')} items={() => artifactShareItems(store, artifact, setError)}>
              <Icon name="square.and.arrow.up" size={16} weight="medium" />
            </DropdownMenu>
          ) : null}
        </div>
        {artifact ? <ArtifactTitle artifact={artifact} onError={setError} onDone={focusLayer} /> : null}
      </div>
      <div className="artifact-body tw:flex-1 tw:min-h-0">
        {html ? (
          <ArtifactFrame id={artifactId} html={html} title={artifact?.title ?? ''} />
        ) : failed ? (
          <VStack gap={6} className="artifact-state tw:h-full tw:grid tw:[place-content:center] tw:text-center tw:[padding:60px_24px_0]">
            <Text size="body" weight="semibold">{tr("Couldn't open the artifact")}</Text>
            <Text size="caption" tone="secondary">{failed}</Text>
          </VStack>
        ) : (
          <div className="artifact-state tw:h-full tw:grid tw:[place-content:center] tw:text-center tw:[padding:60px_24px_0]">
            <Spinner size={18} />
          </div>
        )}
      </div>
      <div className="composer-dock tw:absolute tw:left-0 tw:right-0 tw:bottom-0 tw:z-4 tw:flex-none">
        {error ? <Text as="div" size="caption" tone="danger" role="alert" className="artifact-error tw:[max-width:var(--column)] tw:my-0 tw:mx-auto tw:[padding:0_24px_6px]">{error}</Text> : null}
        {/* A message here replies to the artifact's card, so its bot knows which artifact (`chat::replies`), from this chat
            even when the card is in another chat of its bot's; one published without a card (for another bot) has nothing
            to reply to. */}
        {artifact?.entryId ? <Composer botId={botId} about={artifact} /> : null}
      </div>
    </div>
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
        className="title-pill tw:pointer-events-auto tw:relative tw:flex tw:flex-col tw:items-center tw:gap-0.5 tw:[padding:7px_13px_7px_9px] tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[max-width:60%] tw:[transition:opacity_var(--layout),_transform_var(--layout)] tw:[&:hover_.title-pill-chevron]:[width:calc(10px_*_var(--scale))] tw:[&:hover_.title-pill-chevron]:ml-0 tw:[&:hover_.title-pill-chevron]:opacity-100 tw:[&.hidden-by-call]:opacity-0 tw:[&.hidden-by-call]:[transform:translateY(-8px)] artifact-title-field tw:min-w-60 tw:[font:inherit] tw:[font-size:var(--text-body)] tw:text-center tw:text-text tw:[border:none] tw:outline-none"
        done={(title) => {
          setEditing(false)
          renameArtifact(store, artifact, title, onError)
        }}
      />
    )
  }
  return (
    <Action className="title-pill tw:pointer-events-auto tw:relative tw:flex tw:flex-col tw:items-center tw:gap-0.5 tw:[padding:7px_13px_7px_9px] tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[max-width:60%] tw:[transition:opacity_var(--layout),_transform_var(--layout)] tw:[&:hover_.title-pill-chevron]:[width:calc(10px_*_var(--scale))] tw:[&:hover_.title-pill-chevron]:ml-0 tw:[&:hover_.title-pill-chevron]:opacity-100 tw:[&.hidden-by-call]:opacity-0 tw:[&.hidden-by-call]:[transform:translateY(-8px)]" title={tr('Rename artifact')} onClick={() => setEditing(true)}>
      <HStack as="span" gap={7}>
        <Icon name="chart.bar.doc.horizontal" size={16} color="var(--secondary)" />
        <Text size="body" weight="medium" tone="text" truncate>{artifact.title}</Text>
      </HStack>
    </Action>
  )
}
