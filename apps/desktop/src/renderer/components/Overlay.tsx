import { Dialog as BaseDialog } from '@base-ui/react/dialog'
import { createContext, useContext, useId, useLayoutEffect, useRef, useState, type HTMLAttributes, type KeyboardEvent, type ReactElement, type ReactNode, type RefObject } from 'react'
import { reduceMotion } from '../lib/theme'
import { afterExit } from '../lib/exit-delay'
import { useTr } from '../lib/use-language'
import { Icon } from './Icon'
import { VStack } from './Stack'
import { Text } from './Text'
import './overlay.css'

/** Keeps a layer mounted while it animates away; `shown` drives the CSS transition. */
export function usePresence(open: boolean, exitMs = 300, animateOnMount = true) {
  const [mounted, setMounted] = useState(open)
  const [shown, setShown] = useState(open && !animateOnMount)
  useLayoutEffect(() => {
    if (reduceMotion()) {
      setMounted(open)
      setShown(open)
      return
    }
    if (open) {
      setMounted(true)
      let reveal = 0
      const frame = requestAnimationFrame(() => { reveal = requestAnimationFrame(() => setShown(true)) })
      return () => {
        cancelAnimationFrame(frame)
        cancelAnimationFrame(reveal)
      }
    }
    setShown(false)
    return afterExit(exitMs, () => setMounted(false))
  }, [open, exitMs])
  return { mounted, shown }
}

/**
 * A sheet is portaled onto `document.body`, so it is not inside the title-bar drag strips.
 * Electron treats those strips as window drags and ignores whatever is painted on top.
 * While a sheet, dialog, or menu is mounted (its exit animation included), every drag strip stands down.
 */
let overlayDepth = 0
export function SuspendWindowDrag() {
  useLayoutEffect(() => {
    overlayDepth += 1
    document.documentElement.classList.add('overlay-open')
    return () => {
      overlayDepth -= 1
      if (overlayDepth <= 0) {
        overlayDepth = 0
        document.documentElement.classList.remove('overlay-open')
      }
    }
  }, [])
  return null
}

/** Closes the modal the view is in (kit's `\.dismissModal`). */
export const DismissContext = createContext<() => void>(() => {})
export const useDismiss = () => useContext(DismissContext)

/** Typing in a field that takes every key for something else (the remote screen's keyboard while you control it):
 * Escape is that field's, not the modal's. */
const capturesKeys = (e: Event) => e.target instanceof Element && e.target.closest('[data-captures-keys]') !== null

/**
 * Base UI's open-change for a layer the caller controls: a close request runs `onClose`, unless it is an Escape a
 * key-capturing field keeps (`data-captures-keys`) or the layer can't be dismissed that way.
 */
export function closeRequest(onClose: () => void, allows: (reason: string) => boolean = () => true) {
  return (open: boolean, details: { reason: string; event: Event; cancel: () => void }) => {
    if (open) return
    if (!allows(details.reason) || (details.reason === 'escape-key' && capturesKeys(details.event))) {
      details.cancel()
      return
    }
    onClose()
  }
}

/** Escape inside a sheet, dialog or menu is that layer's: Base UI closes it from a document listener, after React's
 * handlers have run, so the popup marks the key handled for the layers under it (the artifact viewer, the find bar). */
export const claimEscape = (e: KeyboardEvent<HTMLElement>) => {
  if (e.key === 'Escape' && !capturesKeys(e.nativeEvent)) e.preventDefault()
}

/** The open modal's title id, so its `ModalHeader` names the dialog. */
const ModalTitleContext = createContext<string | undefined>(undefined)

/** Focus goes to the modal's `data-autofocus` control (one on a page a thread slid over can't take it), else the card. */
const autofocusTarget = (card: RefObject<HTMLElement | null>) => () =>
  [...(card.current?.querySelectorAll<HTMLElement>('[data-autofocus]') ?? [])].find((el) => !el.closest('[inert]')) ?? card.current

/** The Mac modal (`.codyncSheet`): a centered card over a dim; the content sizes it. Base UI's Dialog keeps focus in
 * it, makes the page behind inert, closes it on Escape and returns focus when it closes. */
export function Sheet({ open, onClose, width, height, maxHeight, dismissOnDim = false, children }: {
  open: boolean
  onClose: () => void
  /** A click outside the card closes it (transient pickers, not forms). */
  dismissOnDim?: boolean
  width?: number | string
  height?: number | string
  /** Without `height` the card fits its content, up to this (and the window). */
  maxHeight?: number | string
  children: ReactNode
}) {
  const last = useRef(children)
  const card = useRef<HTMLDivElement>(null)
  const titleId = useId()
  if (open) last.current = children
  return (
    <BaseDialog.Root open={open} onOpenChange={closeRequest(onClose)} disablePointerDismissal={!dismissOnDim}>
      <BaseDialog.Portal>
        <SuspendWindowDrag />
        <BaseDialog.Backdrop className="modal-dim" />
        <BaseDialog.Viewport className="modal-card" onContextMenu={(e) => e.stopPropagation()}>
          <BaseDialog.Popup ref={card} onKeyDown={claimEscape} className="modal-content" aria-labelledby={titleId} initialFocus={autofocusTarget(card)} style={{ width, height, maxHeight }}>
            <DismissContext.Provider value={onClose}>
              <ModalTitleContext.Provider value={titleId}>
                {open ? children : last.current}
              </ModalTitleContext.Provider>
            </DismissContext.Provider>
          </BaseDialog.Popup>
        </BaseDialog.Viewport>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  )
}

export interface DialogAction {
  title: string
  destructive?: boolean
  disabled?: boolean
  action: () => void
}

/** A centered card over a dimmed screen with the actions and Cancel (`.codyncDialog`). */
export function Dialog({ open, title, message, actions, cancel = 'Cancel', onCancel, onClose, cardClassName, children }: {
  open: boolean
  title: string
  message?: string | null
  actions: DialogAction[]
  cancel?: string | null
  /** Closed without an action; `onClose` follows, as it does after an action. */
  onCancel?: () => void
  onClose: () => void
  /** Extra class on the card, for a dialog that needs a different size. */
  cardClassName?: string
  /** A field between the text and the buttons (a name to type); `data-autofocus` on it takes the focus. */
  children?: ReactNode
}) {
  const tr = useTr()
  const last = useRef({ title, message, actions, children })
  const card = useRef<HTMLDivElement>(null)
  const id = useId()
  if (open) last.current = { title, message, actions, children }
  const dismiss = () => {
    onCancel?.()
    onClose()
  }
  const shownContent = last.current
  // Without Cancel only an action closes it: neither Escape nor a click on the dim does.
  return (
    <BaseDialog.Root open={open} onOpenChange={closeRequest(dismiss, () => cancel !== null)} disablePointerDismissal={cancel === null}>
      <BaseDialog.Portal>
        <SuspendWindowDrag />
        <BaseDialog.Backdrop className="dialog-dim" />
        <BaseDialog.Viewport className="dialog">
          <BaseDialog.Popup ref={card} onKeyDown={claimEscape} role="alertdialog" className={`dialog-card${cardClassName ? ` ${cardClassName}` : ''}`} initialFocus={autofocusTarget(card)}
            aria-labelledby={`${id}-title`} aria-describedby={shownContent.message ? `${id}-message` : undefined}>
            <div className="dialog-text">
              {/* Callers translate the sentence, then insert names. A second pass would also translate a device named "Done". */}
              <Text as="h2" id={`${id}-title`} size="title3" weight="semibold">{shownContent.title}</Text>
              {shownContent.message ? <Text as="div" id={`${id}-message`} size="body" tone="secondary">{shownContent.message}</Text> : null}
            </div>
            {shownContent.children}
            <div className="dialog-buttons">
              {cancel !== null ? (
                <DialogButton autofocus onClick={dismiss}>
                  {tr(cancel)}
                </DialogButton>
              ) : null}
              {shownContent.actions.map((a) => (
                <DialogButton
                  key={a.title}
                  kind={a.destructive ? 'destructive' : 'prominent'}
                  disabled={a.disabled}
                  onClick={() => {
                    onClose()
                    a.action()
                  }}
                >
                  {tr(a.title)}
                </DialogButton>
              ))}
            </div>
          </BaseDialog.Popup>
        </BaseDialog.Viewport>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  )
}

/** A `Dialog`'s button, each on its own fill: neutral (Cancel), `prominent` (the answer) or `destructive`. Also for a
    sheet's footer that answers like a dialog. */
export function DialogButton({ kind, autofocus, disabled, onClick, children }: {
  kind?: 'prominent' | 'destructive'
  autofocus?: boolean
  disabled?: boolean
  onClick: () => void
  children: ReactNode
}) {
  return <button className={`dialog-button${kind ? ` ${kind}` : ''}`} data-autofocus={autofocus || undefined} disabled={disabled} onClick={onClick}>{children}</button>
}

/** A `Dialog`'s text box, focused as it opens: Return, once the IME has finished composing, runs `onSubmit`. */
export function DialogField({ value, onChange, onSubmit, placeholder, label, inputMode }: {
  value: string
  onChange: (value: string) => void
  onSubmit: () => void
  placeholder: string
  label: string
  inputMode?: HTMLAttributes<HTMLInputElement>['inputMode']
}) {
  return (
    <input className="dialog-field" data-autofocus value={value} placeholder={placeholder} aria-label={label} inputMode={inputMode} spellCheck={false}
      onChange={(e) => onChange(e.target.value)}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.nativeEvent.isComposing || e.keyCode === 229) return
        e.preventDefault()
        onSubmit()
      }} />
  )
}

export { AnchoredMenu, type MenuItem } from './Menu'

/** A sheet's content: a full-height column on the page color, usually a ModalHeader and a body. */
export function SheetPage({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={`sheet-page${className ? ` ${className}` : ''}`}>{children}</div>
}

/**
 * A modal's title row: an optional icon, the title (and a line under it), optional trailing
 * actions, and a close button that dismisses the modal, or calls `onClose` for a panel that
 * isn't one. `onClose={null}` leaves the close button out (a modal only its own action ends).
 */
export function ModalHeader({ title, subtitle, icon, trailing, onClose, closeTitle = 'Close' }: {
  title: ReactNode
  subtitle?: ReactNode
  /** An SF Symbol name (shown on a tile), or a picture of its own (an agent's logo). */
  icon?: string | ReactElement
  trailing?: ReactNode
  onClose?: (() => void) | null
  closeTitle?: string
}) {
  const dismiss = useDismiss()
  const titleId = useContext(ModalTitleContext)
  return (
    <div className="modal-header">
      {typeof icon === 'string' ? (
        <span className="modal-header-icon" aria-hidden>
          <Icon name={icon} size={15} />
        </span>
      ) : icon}
      <VStack gap={1} className="modal-title">
        <Text as="h2" id={titleId} size="title3" weight="semibold" tone="text" lines={2}>{title}</Text>
        {subtitle !== undefined ? <Text size="callout" tone="secondary" lines={2} title={typeof subtitle === 'string' ? subtitle : undefined}>{subtitle}</Text> : null}
      </VStack>
      {trailing}
      {onClose === null ? null : <IconButtonBase title={closeTitle} icon="xmark" onClick={onClose ?? dismiss} />}
    </div>
  )
}

/** Plain icon button that lights up on hover and press. Icon-only, labelled for VoiceOver. */
export function IconButtonBase({ title, icon, onClick, selected = false, size = 28, iconSize, disabled, className, buttonRef, menuOpen, tabIndex, systemTip = true }: {
  title: string
  icon: string
  onClick?: (e: React.MouseEvent) => void
  selected?: boolean
  size?: number
  /** Point size of the symbol. Defaults to half the button. */
  iconSize?: number
  disabled?: boolean
  className?: string
  buttonRef?: RefObject<HTMLButtonElement | null>
  /** Set when the button opens a menu: whether that menu is open. */
  menuOpen?: boolean
  /** -1 for a pointer-only button whose action its container offers to the keyboard. */
  tabIndex?: number
  /** Set when a parent draws the hover tip, so the system tooltip does not appear as well. */
  systemTip?: boolean
}) {
  const tr = useTr()
  const label = tr(title)
  return (
    <button
      ref={buttonRef}
      className={`icon-button ${selected ? 'selected' : ''} ${className ?? ''}`}
      style={{ width: size, height: size, borderRadius: size * 0.28 }}
      title={systemTip ? label : undefined}
      aria-label={label}
      aria-haspopup={menuOpen === undefined ? undefined : 'menu'}
      aria-expanded={menuOpen}
      disabled={disabled}
      onClick={onClick}
      tabIndex={tabIndex}
    >
      <Icon name={icon} size={iconSize ?? size / 2} weight="medium" />
    </button>
  )
}
