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

/** What Apple's speech recognition hears and Chromium has no name for, by code. */
const unnamed: Record<string, () => string> = { ks: () => trNow('Kashmiri'), mul: () => trNow('Multiple languages') }

/** A language's name (`zh-TW` or `zh_TW`: "Chinese (Taiwan)") in the one saved in Settings; its id where it has none. */
export function languageName(id: string): string {
  const tag = id.replaceAll('_', '-')
  const code = tag.split('-', 1)[0]!
  try {
    const name = new Intl.DisplayNames([intlLocale(savedLanguage(), systemLanguage())], { type: 'language' }).of(tag) ?? id
    return unnamed[code] ? name.replace(code, unnamed[code]) : name
  } catch {
    return id
  }
}
