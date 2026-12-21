import { DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { usePref } from '../../lib/prefs'
import { dictationEngine, engineOptions } from '../settings/voice-settings'
import { useTr } from '../../lib/use-language'

/** Beside the mic, in its capsule: which speech dictation uses, on-device or a provider on the user's own key. */
export function DictationEngineMenu() {
  const tr = useTr()
  const [engine, setEngine] = usePref(dictationEngine)
  return (
    <DropdownMenu
      className="press composer-engine tw:w-4.5 tw:[height:25px] tw:grid tw:[place-items:center] tw:flex-none tw:pr-1 tw:text-secondary tw:[transition:color_var(--hover)] tw:hover:text-text"
      title={tr('Dictation engine')}
      items={() => engineOptions().map((e) => ({ title: e.label, selected: e.id === engine, action: () => setEngine(e.id) }))}
    >
      <Icon name="chevron.up" size={10} weight="semibold" />
    </DropdownMenu>
  )
}
