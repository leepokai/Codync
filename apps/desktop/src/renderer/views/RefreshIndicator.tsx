import { Spinner } from '../components/Controls'
import { usePresence } from '../components/Overlay'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useTr } from '../lib/use-language'
import { useApp } from '../store/context'

/** Window-wide feedback also stays visible when the sidebar is collapsed. */
export function RefreshIndicator() {
  const app = useApp()
  const tr = useTr()
  const { mounted, shown } = usePresence(app.refreshing, 120)
  if (!mounted) return null
  return (
    <div className={`refresh-indicator tw:absolute tw:top-12 tw:[left:50%] tw:z-1500 tw:pointer-events-none tw:py-2.5 tw:px-4 tw:[border-radius:999px] tw:bg-surface tw:[box-shadow:var(--shadow-m)] tw:opacity-0 tw:[transform:translate(-50%,_-4px)] tw:[transition:opacity_var(--fade),_transform_var(--fade)] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:translate(-50%,_0)] tw:motion-reduce:[transition:none] ${shown ? 'shown' : ''}`} role="status" aria-live="polite">
      <HStack gap={8}>
        <Spinner size={14} />
        <Text size="callout">{tr('Loading…')}</Text>
      </HStack>
    </div>
  )
}
