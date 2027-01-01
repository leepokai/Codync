import { Action, TextInput } from './Primitives'
import { Dialog as BaseDialog } from '@base-ui/react/dialog'
import { createContext, useCallback, useContext, useId, useLayoutEffect, useRef, useState, type ComponentProps, type CSSProperties, type HTMLAttributes, type ReactElement, type ReactNode, type RefObject } from 'react'
import { tileRadius } from '../lib/design-values'
import { reduceMotion } from '../lib/theme'
import { afterExit } from '../lib/exit-delay'
import { useTr } from '../lib/use-language'
import { Icon } from './Icon'
import { claimEscape, closeRequest, SuspendWindowDrag } from './layer'
import { ScrollPage } from './PageFrame'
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

/** Closes the modal the view is in (kit's `\.dismissModal`). */
export const DismissContext = createContext<() => void>(() => {})
export const useDismiss = () => useContext(DismissContext)

/** The open modal's title id, so its `ModalHeader` names the dialog. */
const ModalTitleContext = createContext<string | undefined>(undefined)

/** Focus goes to the modal's `data-autofocus` control (one on a page a thread slid over can't take it), else the card. */
const autofocusTarget = (card: RefObject<HTMLElement | null>) => () =>
  [...(card.current?.querySelectorAll<HTMLElement>('[data-autofocus]') ?? [])].find((el) => !el.closest('[inert]')) ?? card.current

/** The Mac modal (`.codyncSheet`): a centered card over a dim; the content sizes it. Base UI's Dialog keeps focus in
 * it, makes the page behind inert, closes it on Escape and returns focus when it closes. */
export function Sheet({ open, onClose, width, height, maxHeight, growsTo, dismissOnDim = false, children }: {
  open: boolean
  onClose: () => void
  /** A click outside the card closes it (transient pickers, not forms). */
  dismissOnDim?: boolean
  width?: number | string
  height?: number | string
  /** Without `height` the card fits its content, up to this (and the window). */
  maxHeight?: number | string
  /** As `maxHeight`, for content that may still grow while it is open: the card's top stays where it opened, so it grows
   * down and nothing on it moves. */
  growsTo?: number
  children: ReactNode
}) {
  const last = useRef(children)
  const card = useRef<HTMLDivElement>(null)
  const titleId = useId()
  const grows = growsTo !== undefined
  const opened = useCallback((el: HTMLDivElement | null) => {
    card.current = el
    if (grows) el?.style.setProperty('--opened', `${el.offsetHeight}px`)
  }, [grows])
  if (open) last.current = children
  return (
    <BaseDialog.Root open={open} onOpenChange={closeRequest(onClose)} disablePointerDismissal={!dismissOnDim}>
      <BaseDialog.Portal>
        <SuspendWindowDrag />
        <BaseDialog.Backdrop className="modal-dim" />
        <BaseDialog.Viewport className="modal-card" onContextMenu={(e) => e.stopPropagation()}>
          <BaseDialog.Popup ref={opened} onKeyDown={claimEscape} className={`modal-content ${grows ? 'grows' : ''}`} aria-labelledby={titleId} initialFocus={autofocusTarget(card)}
            style={{ width, height, maxHeight, ...(grows && { '--grows-to': `${growsTo}px` }) } as CSSProperties}>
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

/** A centered card over a dimmed screen with the actions and Cancel. */
export function Dialog({ open, title, message, actions, cancel = 'Cancel', onCancel, onClose, cardClassName, children }: {
  open: boolean
  title: string
  message?: ReactNode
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
  const last = useRef({ title, message, actions, cancel, children })
  const card = useRef<HTMLDivElement>(null)
  const id = useId()
  if (open) last.current = { title, message, actions, cancel, children }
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
          <BaseDialog.Popup ref={card} onKeyDown={claimEscape} role="alertdialog" className={`dialog-card ${cardClassName ? ` ${cardClassName}` : ''}`} initialFocus={autofocusTarget(card)}
            aria-labelledby={`${id}-title`} aria-describedby={shownContent.message ? `${id}-message` : undefined}>
            <ScrollPage className="dialog-text">
              {/* Callers translate the sentence, then insert names. A second pass would also translate a device named "Done". */}
              <Text as="h2" id={`${id}-title`} size="title3" weight="semibold">{shownContent.title}</Text>
              {shownContent.message ? <Text as="div" id={`${id}-message`} size="body" tone="secondary">{shownContent.message}</Text> : null}
            </ScrollPage>
            {shownContent.children}
            <div className="dialog-buttons">
              {shownContent.cancel !== null ? (
                <DialogButton autofocus onClick={dismiss}>
                  {tr(shownContent.cancel)}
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
  return <Action className={`dialog-button ${kind ? ` ${kind}` : ''}`} data-autofocus={autofocus || undefined} disabled={disabled} onClick={onClick}>{children}</Action>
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
    <TextInput className="dialog-field" data-autofocus value={value} placeholder={placeholder} aria-label={label} inputMode={inputMode} spellCheck={false}
      onChange={(e) => onChange(e.target.value)}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.nativeEvent.isComposing || e.keyCode === 229) return
        e.preventDefault()
        onSubmit()
      }} />
  )
}

/** A sheet's content: a full-height column on the page color, usually a ModalHeader and a body. */
export function SheetPage({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={`sheet-page ${className ? ` ${className}` : ''}`}>{children}</div>
}

/** What a sheet that is as tall as its content holds under its title: a column that scrolls where the window is too low
 * for all of it. */
export function SheetBody(column: ComponentProps<typeof VStack>) {
  return <ScrollPage className="sheet-body"><VStack {...column} /></ScrollPage>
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
          <Icon name={icon} size={15} scaled={false} />
        </span>
      ) : icon}
      <VStack gap={2} className="modal-title">
        <Text as="h2" id={titleId} size="title3" weight="semibold" tone="text" lines={2}>{title}</Text>
        {subtitle !== undefined ? <Text size="callout" tone="secondary" lines={2}>{subtitle}</Text> : null}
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
    <Action
      ref={buttonRef}
      className={`icon-button ${selected ? 'selected' : ''} ${className ?? ''}`}
      style={{ width: size, height: size, borderRadius: tileRadius(size) }}
      title={systemTip ? label : undefined}
      aria-label={label}
      aria-haspopup={menuOpen === undefined ? undefined : 'menu'}
      aria-expanded={menuOpen}
      disabled={disabled}
      onClick={onClick}
      tabIndex={tabIndex}
    >
      <Icon name={icon} size={iconSize ?? size / 2} weight="medium" />
    </Action>
  )
}
