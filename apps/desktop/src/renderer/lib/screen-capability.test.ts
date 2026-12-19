import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ScreenCapability, ScreenState } from '@shared/models'
import { capabilityRow, computerUseImpossible, computerUseNote, viewingImpossible } from './screen-capability.ts'

const same = (text: string) => text

function screen(use: Partial<ScreenCapability>, remote: Partial<ScreenCapability>, rest: Partial<ScreenState> = {}): ScreenState {
  return {
    enabled: true, connected: true, platform: 'linux', capture: true, input: true, userControl: false, agentBot: null, computerUse: true, viewers: 0, displays: [],
    capabilities: [{ feature: 'computerUse', level: 'full', ...use }, { feature: 'remoteScreen', level: 'full', ...remote }], ...rest,
  }
}

test('a computer says how each of the two is, and why when it is not ready', () => {
  const ready = screen({}, {})
  assert.deepEqual(capabilityRow(ready, 'computerUse', same), { value: 'Ready', why: null })
  assert.deepEqual(capabilityRow({ ...ready, enabled: false }, 'remoteScreen', same), { value: 'Off', why: null })
  const gnome = screen({ level: 'partial', reason: 'asksAfterRestart' }, { level: 'unsupported', reason: 'gstreamerMissing', detail: 'gstreamer1.0-nice' })
  assert.deepEqual(capabilityRow(gnome, 'computerUse', same), { value: 'Partial', why: 'Asks for approval again after each restart' })
  assert.deepEqual(capabilityRow(gnome, 'remoteScreen', same), { value: 'Not available', why: 'Missing package: gstreamer1.0-nice' })
  assert.deepEqual(capabilityRow(screen({ level: 'unsupported', reason: 'later' }, {}), 'computerUse', same), { value: 'Not available', why: null }, 'a newer host’s reason')
  assert.equal(capabilityRow({ ...ready, capabilities: [] }, 'computerUse', same), null, 'an older host')
})

test('Use the computer reads what bots can do, not the Remote screen switch', () => {
  const use = 'Let this bot see the screen and use the mouse and keyboard'
  const off = { enabled: false, connected: false, capture: false }
  assert.equal(computerUseNote(screen({}, {}), same), `${use}. You can watch and take over from your phone.`)
  assert.equal(computerUseNote(screen({}, {}, off), same), `${use}, even with Remote screen off.`)
  assert.equal(computerUseNote(screen({}, { level: 'unsupported', reason: 'notOnWindows' }, off), same), `${use}.`)
  assert.equal(computerUseNote(screen({ level: 'partial', reason: 'noAccessibility' }, {}), same), `${use}. Can't type saved logins: accessibility is off.`)
  const mac = screen({ level: 'unsupported', reason: 'remoteScreenOff' }, {}, { ...off, platform: 'macos' })
  assert.equal(computerUseNote(mac, same), 'Turn on Remote screen on that Mac first.')
  assert.equal(computerUseImpossible(mac), false, 'it can be turned on ahead of setup')
  const server = screen({ level: 'unsupported', reason: 'noDisplay' }, { level: 'unsupported', reason: 'noDisplay' }, off)
  assert.equal(computerUseNote(server, same), 'This computer has no screen.')
  assert.equal(computerUseImpossible(server), true)
})

test('a screen no setup can show says why', () => {
  assert.equal(viewingImpossible(screen({}, { level: 'unsupported', reason: 'systemTooOld' }), same), 'This system is too old.')
  assert.equal(viewingImpossible(screen({}, { level: 'unsupported', reason: 'needsSetup' }), same), null)
  assert.equal(viewingImpossible(screen({}, {}), same), null)
})
