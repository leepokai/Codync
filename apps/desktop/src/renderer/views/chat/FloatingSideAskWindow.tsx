import { useCallback, useEffect, useRef, useState, type AnimationEvent, type PointerEvent, type ReactNode } from 'react'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'
import { clampGeometry, defaultGeometry, moveGeometry, resizeGeometry, type FloatingGeometry, type FloatingResizeDirection } from '@shared/floating-window'
import { closesSideAskOnKey, resizeDirectionOf, startsWindowGesture } from './floating-drag'
import {
  prefersReducedSideAskMotion,
  shouldFinishSideAskExit,
  SIDE_ASK_EXIT_MS,
  initialSideAskMotionState,
  nextSideAskMotionState,
  type SideAskMotionState,
} from './floating-side-ask-motion'
import { SideAskPanel } from './SideAskPanel'
import './floating-side-ask.css'

/**
 * The side question beside the chat: a small window the user can drag anywhere and resize from any of its four edges
 * or corners. It floats over the conversation without touching the right workbench, so a preview or the details can
 * stay open next to it. Drag and resize use Pointer Events so a mouse, pen or trackpad all behave the same; a
 * press on one of its own controls (the back and close buttons first of all) is never taken as the start of a drag.
 */
export function FloatingSideAskWindow({ open, name, onClose, onBack, children }: {
  open: boolean
  /** Whose chat this asks about, shown after the title. */
  name?: string
  children: ReactNode
  onClose: () => void
  onBack: () => void
}) {
  const tr = useTr()
  const [box, setBox] = useState<FloatingGeometry | null>(null)
  const [resizing, setResizing] = useState(false)
  const [motionState, setMotionState] = useState<SideAskMotionState>(() => initialSideAskMotionState(open))
  const shell = useRef<HTMLDivElement | null>(null)
  const exitTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const gesture = useRef<{
    kind: 'move' | FloatingResizeDirection
    start: { x: number; y: number }
    origin: FloatingGeometry
  } | null>(null)

  useEffect(() => {
    if (open) {
      if (exitTimer.current !== null) {
        clearTimeout(exitTimer.current)
        exitTimer.current = null
      }
      setMotionState('open')
      return
    }
    setMotionState((current) => nextSideAskMotionState(false, current, prefersReducedSideAskMotion()))
  }, [open])

  useEffect(() => {
    if (motionState !== 'closing' || open) return
    exitTimer.current = setTimeout(() => {
      exitTimer.current = null
      setMotionState('closed')
    }, SIDE_ASK_EXIT_MS)
    return () => {
      if (exitTimer.current !== null) {
        clearTimeout(exitTimer.current)
        exitTimer.current = null
      }
    }
  }, [motionState, open])

  const finishExit = useCallback(() => {
    if (exitTimer.current !== null) {
      clearTimeout(exitTimer.current)
      exitTimer.current = null
    }
    setMotionState('closed')
  }, [])

  const focusInput = useCallback(() => {
    shell.current?.querySelector<HTMLInputElement>('.side-ask-input')?.focus()
  }, [])

  useEffect(() => {
    if (open && motionState === 'open') focusInput()
  }, [open, motionState, focusInput])

  const onShellAnimationEnd = useCallback((event: AnimationEvent<HTMLDivElement>) => {
    if (!shouldFinishSideAskExit(motionState, open, event.target === event.currentTarget, event.animationName)) return
    finishExit()
  }, [motionState, open, finishExit])

  const place = useCallback(() => {
    setBox((current) => clampGeometry(current ?? defaultGeometry({ width: window.innerWidth, height: window.innerHeight }), {
      width: window.innerWidth,
      height: window.innerHeight,
    }))
  }, [])

  useEffect(() => {
    if (!open) return
    place()
    window.addEventListener('resize', place)
    return () => window.removeEventListener('resize', place)
  }, [open, place])

  // Escape closes it, as a panel would; an input method composing a word keeps its own Escape.
  useEffect(() => {
    if (!open) return
    const onKey = (event: KeyboardEvent) => {
      if (closesSideAskOnKey(event.key, event.isComposing)) onClose()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [open, onClose])

  const begin = useCallback((kind: 'move' | FloatingResizeDirection, event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0 || !box || !startsWindowGesture(kind, event.target)) return
    event.preventDefault()
    event.currentTarget.setPointerCapture(event.pointerId)
    gesture.current = { kind, start: { x: event.clientX, y: event.clientY }, origin: box }
    if (kind !== 'move') setResizing(true)
  }, [box])

  const continueGesture = useCallback((event: PointerEvent<HTMLElement>) => {
    const action = gesture.current
    if (!action) return
    const viewport = { width: window.innerWidth, height: window.innerHeight }
    const next = action.kind === 'move'
      ? moveGeometry(action.origin, action.start, { x: event.clientX, y: event.clientY })
      : resizeGeometry(action.origin, action.start, { x: event.clientX, y: event.clientY }, viewport, action.kind)
    setBox(clampGeometry(next, viewport))
  }, [])

  const end = useCallback((event: PointerEvent<HTMLElement>) => {
    if (!gesture.current) return
    gesture.current = null
    setResizing(false)
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId)
  }, [])

  const stopGesture = useCallback(() => {
    if (!gesture.current) return
    gesture.current = null
    setResizing(false)
  }, [])

  useEffect(() => {
    if (!open) return
    window.addEventListener('blur', stopGesture)
    return () => {
      window.removeEventListener('blur', stopGesture)
      stopGesture()
    }
  }, [open, stopGesture])

  const beginResize = useCallback((event: PointerEvent<HTMLDivElement>) => {
    const direction = resizeDirectionOf(event.target)
    if (!direction) return
    begin(direction, event)
  }, [begin])

  const resizeHandles = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const

  if (motionState === 'closed') return null
  return (
    <div
      ref={shell}
      className={`floating-side-ask${resizing ? ' is-resizing' : ''}`}
      data-state={motionState}
      inert={motionState === 'closing' ? true : undefined}
      style={box ? { left: box.x, top: box.y, width: box.width, height: box.height } : { visibility: 'hidden' }}
      role="dialog"
      aria-label={tr('Side question')}
      onBlur={stopGesture}
      onAnimationEnd={onShellAnimationEnd}
    >
      <div
        className="floating-side-ask-titlebar"
        title={tr('Drag to move')}
        onPointerDown={(event) => begin('move', event)}
        onPointerMove={continueGesture}
        onPointerUp={end}
        onPointerCancel={end}
        onLostPointerCapture={stopGesture}
      >
        <button
          type="button"
          className="floating-side-ask-back"
          aria-label={tr('Back to main conversation')}
          title={tr('Back to main conversation')}
          onClick={onBack}
        >
          <Icon name="arrow.left" size={14} />
          <span className="floating-side-ask-back-text">{tr('Main conversation')}</span>
        </button>
        <span className="floating-side-ask-divider" />
        <Icon name="bubble.left.and.bubble.right" size={13} color="var(--secondary)" />
        <span className="floating-side-ask-title">{tr('Side question')}</span>
        {name ? <span className="floating-side-ask-name">· {name}</span> : null}
        <span className="floating-side-ask-space" />
        <IconButton title={tr('Close side question')} icon="xmark" size={24} onClick={onClose} />
      </div>
      <div className="floating-side-ask-body" data-no-drag>{children}</div>
      {resizeHandles.map((direction) => (
        <div
          key={direction}
          className={`floating-side-ask-resize resize-${direction}`}
          data-resize={direction}
          title={tr('Drag to resize')}
          onPointerDown={beginResize}
          onPointerMove={continueGesture}
          onPointerUp={end}
          onPointerCancel={end}
          onLostPointerCapture={stopGesture}
        />
      ))}
    </div>
  )
}

/** The panel's own frame: the floating window owns the drag bar, so the panel needs only its conversation. */
export function FloatingSideAskContent(props: Parameters<typeof SideAskPanel>[0]) {
  return <SideAskPanel {...props} floating />
}
