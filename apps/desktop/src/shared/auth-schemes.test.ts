import assert from 'node:assert/strict'
import { test } from 'node:test'
import * as authentication from '../main/browser-authentication.ts'
import { environmentProfile } from './environment.ts'
import { loadMainModule } from './test-support/main-module.ts'

const identity = environmentProfile('dev')
const schemes = [identity.scheme, identity.appId]

function launch(platform: string, isPackaged: boolean, env: Record<string, string>) {
  const registered: string[] = []
  const listeners: string[] = []
  const app = {
    isPackaged,
    setAsDefaultProtocolClient: (scheme: string) => registered.push(scheme),
    on: (event: string) => listeners.push(event),
  }
  const auth = loadMainModule<typeof import('../main/auth.ts')>('auth', {
    './browser-authentication': authentication, './environment': { identity }, './headless': {}, electron: { app },
  }, { process: { platform, env, defaultApp: !isPackaged, argv: ['electron', 'app'] } })
  auth.registerSchemes()
  assert.deepEqual(listeners, ['open-url'])
  return registered
}

test('a Mac sandbox listens for callbacks without claiming either installed Dev scheme', () => {
  assert.deepEqual(launch('darwin', false, { CODYNC_HOME: '/sandbox' }), [])
  assert.deepEqual(launch('darwin', false, { CODYNC_HEADLESS: '1' }), [])
})

test('installed apps and non-Mac development runs still register both callbacks', () => {
  for (const platform of ['darwin', 'linux', 'win32']) {
    assert.deepEqual(launch(platform, true, { CODYNC_HOME: '/sandbox' }), schemes)
    if (platform !== 'darwin') assert.deepEqual(launch(platform, false, { CODYNC_HOME: '/sandbox' }), schemes)
  }
})
