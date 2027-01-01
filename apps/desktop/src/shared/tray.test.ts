import assert from 'node:assert/strict'
import path from 'node:path'
import { test } from 'node:test'
import * as appFormat from './app-format.ts'
import type { UpdateProblem, UpdateState } from './ipc.ts'
import * as island from './island.ts'
import * as l10n from './l10n.ts'
import { loadMainModule } from './test-support/main-module.ts'
import * as trayUsage from './tray-usage.ts'
import * as updateAction from './update-action.ts'

/** A row of the system menu, as the app hands it over. */
interface Row { label?: string; submenu?: Row[]; click?: () => void }

/** What the menu bar icon's Settings › Updates says below the version, on a computer set to `locale`. */
function belowVersion(error: UpdateProblem | null, locale: string, check = () => {}): Row[] {
  const state: UpdateState = { supported: true, checking: false, availableVersion: '2.11.3', downloadPercent: null, staged: false, installing: false, autoCheck: true, autoDownload: true, lastCheck: null, error }
  let menu: Row[] = []
  const { Tray } = loadMainModule<{ Tray: new (deps: object) => object }>('tray', {
    'node:path': path,
    electron: {
      app: { isPackaged: true, getName: () => 'Codync', getVersion: () => '2.11.2', getLocale: () => locale },
      clipboard: {},
      Menu: { buildFromTemplate: (rows: Row[]) => rows },
      nativeImage: { createFromPath: () => ({ setTemplateImage() {} }), createMenuSymbol: () => null },
      shell: {},
      Tray: class { setToolTip() {} setContextMenu(rows: Row[]) { menu = rows } },
    },
    './dock': { showInDock: () => true },
    './environment': { identity: { environment: 'main' } },
    './host-controller': { prefs: { get: () => undefined } },
    './island': { islandSupported: false },
    './login-item': { launchAtLogin: () => false },
    '../shared/app-format': appFormat,
    '../shared/island': island,
    '../shared/l10n': l10n,
    '../shared/tray-usage': trayUsage,
    '../shared/update-action': updateAction,
  }, { process: { platform: 'darwin', resourcesPath: '/Resources' } })
  new Tray({ host: { state: { kind: 'running' } }, updates: { state, check } })
  const tr = (text: string) => l10n.translate(text, 'system', locale)
  const open = (rows: Row[], label: string) => [...rows.find((row) => row.label === tr(label))?.submenu ?? []]
  const updates = open(open(menu, 'Settings'), 'Updates')
  const version = updates.findIndex((row) => row.label === tr('Version {version}').replace('{version}', '2.11.2'))
  assert.notEqual(version, -1)
  return updates.slice(version + 1)
}

test("the menu bar's Updates menu says what went wrong with an update, in the app's language, and its Retry tries again", () => {
  const problems: [UpdateProblem, string][] = [
    [{ kind: 'notInstalled', chosen: false }, "The update didn't install. Try again, or download Codync again from codync.dev. Your bots and chats stay."],
    [{ kind: 'mustMove', chosen: true }, "Codync can't update itself where it is now. Move it to the Applications folder, open it there and update again."],
    [{ kind: 'failed', message: 'net::ERR_INTERNET_DISCONNECTED' }, 'net::ERR_INTERNET_DISCONNECTED'],
  ]
  for (const [problem, text] of problems) {
    let tries = 0
    const rows = belowVersion(problem, 'en-US', () => { tries++ })
    assert.deepEqual(rows.map((row) => row.label), [text, 'Retry installing update'])
    rows[1]?.click?.()
    assert.equal(tries, 1)
    const translated = belowVersion(problem, 'zh-TW')[0]?.label
    assert.equal(translated, l10n.translate(text, 'zh-Hant'))
    assert.equal(translated === text, problem.kind === 'failed', "only the system's words stay as they came")
  }
  assert.deepEqual(belowVersion(null, 'en-US'), [], 'nothing went wrong')
})
