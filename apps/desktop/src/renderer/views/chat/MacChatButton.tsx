import { Action } from '../../components/Primitives'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'

/**
 * The chat's one circular surface (floating chevrons, inspector actions, Jump to latest):
 * a directional arrow nudges toward `direction` on hover and press; pressing scales to 94%.
 * `title` is an English catalog phrase: it shows in the app language, as the tooltip and the accessible name.
 */
export function MacChatButton({ title, icon, onClick, direction = [0, 0], size = 32, className }: {
  title: string
  icon: string
  onClick: () => void
  direction?: [number, number]
  size?: number
  className?: string
}) {
  const label = useTr()(title)
  return (
    <Action
      className={`mac-chat-button tw:rounded-full tw:[background:var(--chat-button)] tw:text-secondary tw:grid tw:[place-items:center] tw:flex-none tw:relative tw:overflow-hidden tw:[transition:transform_var(--morph),_color_var(--hover)] tw:[&_>_*]:[transition:translate_var(--morph)] tw:hover:text-text tw:[&:hover_>_*]:[translate:calc(var(--dx)_*_1px)_calc(var(--dy)_*_1px)] tw:active:[transform:scale(0.94)] tw:active:[transition:transform_var(--press)] tw:[&:active_>_*]:[translate:calc(var(--dx)_*_1.5px)_calc(var(--dy)_*_1.5px)] tw:[&.ringed]:bg-background tw:[&.ringed]:text-text tw:[&.ringed]:[box-shadow:0_0_0_1px_var(--chrome-stroke),_0_1px_2px_rgba(0,_0,_0,_0.04)] tw:motion-reduce:[&:hover_>_*]:[translate:none] tw:motion-reduce:[&:active_>_*]:[translate:none] tw:motion-reduce:active:[transform:none] ${className ?? ''}`}
      title={label}
      aria-label={label}
      onClick={onClick}
      style={{ width: size, height: size, ['--dx' as string]: direction[0], ['--dy' as string]: direction[1] }}
    >
      <Icon name={icon} size={size / 2} weight="medium" />
    </Action>
  )
}
