import { Action, TextInput } from './Primitives'
import { Dialog as BaseDialog } from '@base-ui/react/dialog'
import { createContext, useContext, useId, useLayoutEffect, useRef, useState, type HTMLAttributes, type ReactElement, type ReactNode, type RefObject } from 'react'
import { reduceMotion } from '../lib/theme'
import { afterExit } from '../lib/exit-delay'
import { useTr } from '../lib/use-language'
import { Icon } from './Icon'
import { claimEscape, closeRequest, SuspendWindowDrag } from './layer'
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
        <BaseDialog.Backdrop className="modal-dim tw:fixed tw:inset-0 tw:z-100 tw:[background:var(--scrim)] tw:[transition:opacity_var(--layout)] tw:[&[data-starting-style]]:opacity-0 tw:[&[data-ending-style]]:opacity-0 tw:[&[data-ending-style]]:pointer-events-none" />
        <BaseDialog.Viewport className="modal-card tw:fixed tw:inset-0 tw:z-100 tw:grid tw:[place-items:center] tw:[&[data-ending-style]]:pointer-events-none" onContextMenu={(e) => e.stopPropagation()}>
          <BaseDialog.Popup ref={card} onKeyDown={claimEscape} className="modal-content tw:relative tw:[max-width:calc(100vw_-_48px)] tw:[max-height:calc(100vh_-_48px)] tw:bg-sheet tw:[border-radius:var(--radius-l)] tw:overflow-hidden tw:[box-shadow:var(--shadow-xl)] tw:[transition:opacity_var(--layout),_transform_var(--layout)] tw:flex tw:flex-col tw:[&_>_*]:min-h-0 tw:[&[data-starting-style]]:opacity-0 tw:[&[data-ending-style]]:opacity-0 tw:[&[data-starting-style]]:[transform:scale(0.96)] tw:[&[data-ending-style]]:[transform:scale(0.96)] tw:[&_.card-form-content]:[padding:8px_20px_20px] tw:focus:outline-none tw:[&_>_.details-panel_.details-identity]:pt-5 tw:[&_>_.details-panel_.details-scroll:focus]:outline-none tw:[&_>_.computer-access]:flex-1 tw:[&_>_.computer-access]:min-h-0" aria-labelledby={titleId} initialFocus={autofocusTarget(card)} style={{ width, height, maxHeight }}>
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
        <BaseDialog.Backdrop className="dialog-dim tw:[&[data-starting-style]]:opacity-0 tw:[&[data-ending-style]]:opacity-0 tw:[&[data-ending-style]]:pointer-events-none tw:fixed tw:inset-0 tw:z-200 tw:[background:var(--scrim)] tw:[transition:opacity_var(--fade)]" />
        <BaseDialog.Viewport className="dialog tw:[&[data-ending-style]]:pointer-events-none tw:fixed tw:inset-0 tw:z-200 tw:grid tw:[place-items:center]">
          <BaseDialog.Popup ref={card} onKeyDown={claimEscape} role="alertdialog" className={`dialog-card tw:[&[data-starting-style]]:opacity-0 tw:[&[data-ending-style]]:opacity-0 tw:[&[data-starting-style]]:[transform:scale(0.98)] tw:[&[data-ending-style]]:[transform:scale(0.98)] tw:relative tw:[transition:opacity_var(--fade),_transform_var(--fade)] tw:[width:fit-content] tw:[min-width:min(340px,_calc(100vw_-_48px))] tw:[max-width:min(440px,_calc(100vw_-_48px))] tw:p-5 tw:bg-sheet tw:[border-radius:var(--radius-l)] tw:[box-shadow:var(--shadow-xl)] tw:flex tw:flex-col tw:gap-4.5 tw:[&_>_:not(.dialog-buttons)]:[contain:inline-size] tw:focus:outline-none tw:[&.workflow-script-dialog]:[width:min(960px,_calc(100vw_-_48px))] tw:[&.workflow-script-dialog]:[max-width:none] tw:[&.workflow-script-dialog]:[max-height:calc(100vh_-_48px)] ${cardClassName ? ` ${cardClassName}` : ''}`} initialFocus={autofocusTarget(card)}
            aria-labelledby={`${id}-title`} aria-describedby={shownContent.message ? `${id}-message` : undefined}>
            <div className="dialog-text tw:flex tw:flex-col tw:gap-1.5 tw:text-text tw:[line-height:1.45] tw:wrap-anywhere">
              {/* Callers translate the sentence, then insert names. A second pass would also translate a device named "Done". */}
              <Text as="h2" id={`${id}-title`} size="title3" weight="semibold">{shownContent.title}</Text>
              {shownContent.message ? <Text as="div" id={`${id}-message`} size="body" tone="secondary">{shownContent.message}</Text> : null}
            </div>
            {shownContent.children}
            <div className="dialog-buttons tw:flex tw:flex-wrap tw:justify-end tw:gap-2">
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
  return <Action className={`dialog-button tw:[font-size:var(--text-body)] tw:font-medium tw:text-center tw:[min-height:calc(32px_*_var(--scale))] tw:max-w-full tw:py-0 tw:px-3.5 tw:rounded-full tw:bg-field tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis tw:[transition:background-color_var(--hover),_transform_var(--press),_opacity_var(--press)] tw:[&:not(.prominent):not(.destructive):hover]:[background:rgba(var(--text-rgb),_0.1)] tw:[&.prominent]:bg-accent-fill tw:[&.prominent]:text-on-accent tw:[&.destructive]:bg-danger-fill tw:[&.destructive]:text-on-danger tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&:active:not(:disabled)]:opacity-85 tw:disabled:opacity-40 ${kind ? ` ${kind}` : ''}`} data-autofocus={autofocus || undefined} disabled={disabled} onClick={onClick}>{children}</Action>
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
    <TextInput className="dialog-field tw:w-full tw:h-8 tw:py-0 tw:px-3 tw:[border:1px_solid_var(--stroke-strong)] tw:[border-radius:var(--radius-s)] tw:text-text tw:[font-size:var(--text-body)] tw:select-text tw:[cursor:text] tw:[transition:border-color_var(--hover)] tw:focus:[border-color:rgba(var(--text-rgb),_0.5)]" data-autofocus value={value} placeholder={placeholder} aria-label={label} inputMode={inputMode} spellCheck={false}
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
  return <div className={`sheet-page tw:flex tw:flex-col tw:h-full tw:bg-background tw:[&.settings-voice-sheet]:w-110 tw:[&.settings-voice-sheet]:h-150 ${className ? ` ${className}` : ''}`}>{children}</div>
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
    <div className="modal-header tw:flex tw:items-center tw:gap-3 tw:min-h-16 tw:[padding:16px_14px_4px_22px] tw:flex-none tw:[&_>_.agent-tile]:bg-field">
      {typeof icon === 'string' ? (
        <span className="modal-header-icon tw:w-8 tw:h-8 tw:flex-none tw:grid tw:[place-items:center] tw:[border-radius:var(--radius-s)] tw:bg-field tw:text-text" aria-hidden>
          <Icon name={icon} size={15} />
        </span>
      ) : icon}
      <VStack gap={1} className="modal-title tw:flex-1 tw:min-w-0 tw:[&_h2]:[text-wrap:balance]">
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
    <Action
      ref={buttonRef}
      className={`icon-button tw:grid tw:[place-items:center] tw:text-secondary tw:flex-none tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:[&:hover:not(:disabled)]:text-text tw:[&:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.08)] tw:[&:active:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&.selected]:bg-accent-fill tw:[&.selected]:text-on-accent tw:disabled:opacity-35 ${selected ? 'selected' : ''} ${className ?? ''}`}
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
    </Action>
  )
}
