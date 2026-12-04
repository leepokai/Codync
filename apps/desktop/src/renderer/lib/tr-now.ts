import { translate, systemLanguage, type AppLanguage } from '../../shared/l10n.ts'

/** The Settings choice without the window: the `appLanguage` pref is stored under this key. */
function savedLanguage(): AppLanguage {
  try {
    const raw = localStorage.getItem('appLanguage')
    return raw === null ? 'system' : JSON.parse(raw) as AppLanguage
  } catch {
    return 'system'
  }
}

/** Translates for the language saved in Settings, outside a component (stores, engines, helpers). */
export function trNow(text: string): string {
  return translate(text, savedLanguage(), systemLanguage())
}
