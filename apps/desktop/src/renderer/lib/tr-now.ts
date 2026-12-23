import { intlLocale, translate, systemLanguage, type AppLanguage } from '../../shared/l10n.ts'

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

/** A language's name (`zh-TW`: "Chinese (Taiwan)") in the one saved in Settings; its id where it has none. */
export function languageName(id: string): string {
  try {
    return new Intl.DisplayNames([intlLocale(savedLanguage(), systemLanguage())], { type: 'language' }).of(id) ?? id
  } catch {
    return id
  }
}
