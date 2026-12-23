import { TextInput } from '../../components/Primitives'
import { useCallback, useEffect, useRef, useState, type RefObject } from 'react'
import { artifactCardURL, artifactViewerURL, bottomInsetMessage, type Artifact } from '@shared/artifacts'
import type { MenuItem } from '../../components/Menu'
import type { BotStore } from '../../store/bot-store'
import type { ArtifactHTML } from '../../store/artifacts'
import { useTr } from '../../lib/use-language'
import './library.css'

/** A viewer's page and how much of its end the message box covers: the page keeps what it has there clear of the box. */
export interface CoveredPage {
  frame: RefObject<HTMLIFrameElement | null>
  height: RefObject<number>
  /** Says the height to the page, which needs it again each time it loads. */
  tell: () => void
}

/** `CoveredPage`, and what hears the box's height (`PageFrame`). */
export function useCoveredPage(): [CoveredPage, (height: number) => void] {
  const frame = useRef<HTMLIFrameElement>(null)
  const height = useRef(0)
  // To any origin: a count of pixels, for whatever page the frame holds.
  const tell = useCallback(() => frame.current?.contentWindow?.postMessage(bottomInsetMessage(height.current), '*'), [])
  const cover = useCallback((next: number) => {
    height.current = next
    tell()
  }, [tell])
  return [{ frame, height, tell }, cover]
}

/**
 * An artifact in a frame of its own origin (`main/artifacts.ts`): the whole artifact in its viewer (`covered`), or in a
 * card its top, scaled down and out of reach of the pointer.
 */
export function ArtifactFrame({ id, html, title, covered }: { id: string; html: ArtifactHTML; title: string; covered?: CoveredPage }) {
  const preview = !covered
  const [src, setSrc] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    const address = () => (covered ? artifactViewerURL(id, html.updatedAt, covered.height.current) : artifactCardURL(id, html.updatedAt))
    void window.codync.artifacts.show(id, html.bytes).then(() => live && setSrc(address()), console.error)
    return () => {
      live = false
    }
  }, [id, html])
  if (src === null) return null
  return (
    <iframe
      ref={covered?.frame}
      onLoad={covered?.tell}
      className={preview ? 'artifact-frame preview' : 'artifact-frame'}
      src={src}
      title={title}
      // Its own origin already keeps it from the app; same-origin lets the artifact keep its own storage. A card opens nothing.
      sandbox={preview ? 'allow-scripts allow-same-origin' : 'allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads'}
      tabIndex={preview ? -1 : undefined}
      aria-hidden={preview || undefined}
      loading="lazy"
    />
  )
}

/** A title being edited in place: Return keeps it, Escape leaves it as it was. */
export function TitleField({ initial, className, done }: { initial: string; className: string; done: (title: string | null) => void }) {
  const tr = useTr()
  const [draft, setDraft] = useState(initial)
  const finished = useRef(false)
  const finish = (title: string | null) => {
    if (finished.current) return
    finished.current = true
    done(title && title !== initial ? title : null)
  }
  return (
    <TextInput
      className={className}
      autoFocus
      value={draft}
      maxLength={200}
      aria-label={tr('Artifact title')}
      placeholder={tr('Artifact title')}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => finish(draft.trim())}
      onKeyDown={(e) => {
        if (e.key === 'Enter') finish(draft.trim())
        if (e.key === 'Escape') {
          // Escape cancels the rename, not the artifact behind it.
          e.stopPropagation()
          finish(null)
        }
      }}
    />
  )
}

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** Renames an artifact; what went wrong goes to `onError`. */
export function renameArtifact(store: BotStore, artifact: Artifact, title: string | null, onError: (message: string | null) => void) {
  if (title) store.artifacts.rename(store.client, artifact.botId, artifact.id, title).then(() => onError(null), (e: unknown) => onError(errorText(e)))
}

/** The artifact's share menu: Save as HTML (the native Save dialog) and Open in browser. */
export function artifactShareItems(store: BotStore, artifact: Artifact, onError: (message: string | null) => void): MenuItem[] {
  const run = (work: () => Promise<void>) => () => void work().then(() => onError(null), (e: unknown) => onError(errorText(e)))
  return [
    { title: 'Save as HTML', icon: 'arrow.down.to.line', action: run(() => store.artifacts.save(store.client, artifact)) },
    { title: 'Open in browser', icon: 'safari', action: run(() => store.artifacts.openInBrowser(store.client, artifact)) },
  ]
}
