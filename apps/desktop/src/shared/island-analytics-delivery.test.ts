import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { EventEmitter } from 'node:events'
import path from 'node:path'
import { test } from 'node:test'
import * as analytics from './analytics.ts'
import { AnalyticsQueue } from './analytics-queue.ts'
import * as hostAttached from '../main/host-attached.ts'
import * as hostSetup from './host-setup.ts'
import { deferred, loadMainModule, settle } from './test-support/main-module.ts'

const discarded = { event: 'island_buffered_hide_completion_discarded' } as const
const remoteURL = 'http://127.0.0.1:19399'

function fixture(enabled?: boolean) {
  const requests: { body: { event: string; app: string; report: { uuid: string; timestamp: string } }; signal: AbortSignal }[] = []
  const replies: (() => Promise<Response> | Response)[] = []
  let setting: { url: string; method: 'hello' | 'setAnalytics'; reply: Promise<Response> } | undefined
  let proxyCall!: (_event: unknown, url: string, token: string, method: string, params: unknown, timeout: number) => Promise<unknown>
  const fetch = async (input: string, init: RequestInit) => {
    if (setting && input === `${setting.url}/api/${setting.method}`) {
      return setting.reply
    }
    assert.equal(input, `${controller.baseURL}/api/track`)
    requests.push({ body: JSON.parse(String(init.body)), signal: init.signal! })
    return replies.shift()?.() ?? Response.json({})
  }
  const electron = {
    app: { on() {} },
    ipcMain: { on() {}, handle: (_channel: string, handler: typeof proxyCall) => { proxyCall = handler } },
  }
  const environment = { identity: { environment: 'main', port: 19222, dataFolder: '.codync' } }
  const controller = loadMainModule<typeof import('../main/host-controller.ts')>('host-controller', {
    'node:child_process': {}, 'node:crypto': {}, 'node:events': { EventEmitter }, 'node:fs': {},
    'node:os': { homedir: () => '/test', platform: () => 'linux' }, 'node:path': path,
    electron, './screen': {}, './environment': environment, './login-item': { launchAtLogin: () => false },
    '../shared/environment': {}, '../shared/host-setup': hostSetup,
  }, { process: { env: {} }, fetch })
  const saved = new Map<string, unknown>([['analyticsEnabled', enabled]])
  const preferences = {
    get: (key: string) => saved.get(key),
    set: (key: string, value: unknown) => { saved.set(key, value) },
  }
  const main = loadMainModule<typeof import('../main/analytics.ts')>('analytics', {
    'node:crypto': { randomUUID }, 'node:fs': {}, 'node:path': path, electron,
    '../shared/analytics': analytics, '../shared/analytics-queue': { AnalyticsQueue }, '../shared/host-setup': hostSetup,
    './environment': environment, './host-attached': hostAttached, './host-controller': { ...controller, prefs: preferences },
  }, { Date })
  const proxy = loadMainModule<typeof import('../main/host-proxy.ts')>('host-proxy', {
    electron, './analytics': main, './host-controller': controller,
    './stream-stamp': { streamStamp: () => [0, 0] as const },
  }, { fetch, URL })
  const host = new controller.HostController()
  host.local = { computerId: 'local', baseURL: controller.baseURL, token: 'token' }
  proxy.registerHostProxy(host)
  return {
    requests, replies, host, preference: () => saved.get('analyticsEnabled'),
    track: () => main.track(host, discarded),
    running: () => { host.state = { kind: 'running' }; host.emit('change') },
    async consent(method: 'hello' | 'setAnalytics', enabled: boolean, url = controller.baseURL, gate?: Promise<void>) {
      const value = method === 'hello' ? { analytics: enabled } : { enabled }
      setting = { url, method, reply: Promise.resolve(gate).then(() => Response.json(value)) }
      const call = proxyCall(null, url, 'token', method, { enabled }, 5000)
      setting = undefined
      assert.deepEqual(JSON.parse(JSON.stringify(await call)), {
        ok: true, value,
      })
    },
  }
}

test('a cached opt-out blocks collection, and only local Host consent can re-enable it', async () => {
  const f = fixture(false)
  f.track()
  await f.consent('hello', true, remoteURL)
  f.running()
  f.track()
  assert.equal(f.preference(), false)
  assert.equal(f.requests.length, 0)
  await f.consent('hello', true)
  assert.equal(f.preference(), true)
  assert.equal(f.requests.length, 0, 'reports from while opted out were not buffered')
  f.track()
  await settle()
  assert.equal(f.requests.length, 1)
})

test('local hello opt-out clears offline reports before the Host reconnects', async () => {
  const f = fixture()
  f.track()
  await f.consent('hello', false)
  assert.equal(f.preference(), false)
  await f.consent('hello', true)
  f.running()
  await settle()
  assert.equal(f.requests.length, 0)
})

test('a delayed hello does not undo a newer local opt-out', async () => {
  const f = fixture(true)
  const hello = deferred()
  const stale = f.consent('hello', true, undefined, hello.promise)
  await f.consent('setAnalytics', false)
  hello.resolve()
  await stale
  assert.equal(f.preference(), false)
  f.running()
  f.track()
  assert.equal(f.requests.length, 0)
})

for (const result of ['accepted', 'lost reply'] as const) {
  test(`opting out abandons the in-flight report (${result}) and pending reports even after opting in again`, async (t) => {
    t.mock.timers.enable({ apis: ['Date'], now: 0 })
    const f = fixture()
    const inFlight = deferred<Response>()
    f.replies.push(() => inFlight.promise)
    f.running()
    f.track()
    f.track()
    await f.consent('setAnalytics', false, remoteURL)
    assert.equal(f.preference(), undefined)
    assert.equal(f.requests[0]?.signal.aborted, false)
    await f.consent('setAnalytics', false)
    assert.equal(f.requests[0]?.signal.aborted, true)
    f.track()
    await f.consent('setAnalytics', true)
    t.mock.timers.tick(1000)
    f.track()
    assert.equal(f.requests.length, 1, 'no concurrent call while the old attempt settles')
    if (result === 'accepted') inFlight.resolve(Response.json({}))
    else inFlight.reject(new Error('reply lost'))
    await settle()
    assert.equal(f.requests.length, 2, 'only the fresh report was sent')
    assert.notEqual(f.requests[0]?.body.report.uuid, f.requests[1]?.body.report.uuid)
    assert.equal(f.requests[1]?.body.report.timestamp, '1970-01-01T00:00:01.000Z')
  })
}

test('an older Host refusing a report does not block the next one', async () => {
  const f = fixture()
  f.replies.push(() => Response.json({ error: 'unknown event' }, { status: 400 }))
  f.track()
  f.track()
  f.running()
  await settle()
  assert.equal(f.requests.length, 2)
  assert.notEqual(f.requests[0]?.body.report.uuid, f.requests[1]?.body.report.uuid)
  f.running()
  assert.equal(f.requests.length, 2, 'the refused report is not retried')
})

test('temporary Host failure and a lost reply retry the exact report, even across UTC midnight', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-12-14T23:59:59.900Z') })
  const f = fixture()
  f.replies.push(
    () => Response.json({}, { status: 503 }),
    () => Promise.reject(new Error('reply lost after accepting the event')),
  )
  f.track()
  f.running()
  await settle()
  assert.equal(f.requests.length, 1)
  t.mock.timers.tick(1000)
  f.running()
  await settle()
  assert.equal(f.requests.length, 2)
  f.running()
  await settle()
  const [first, second, third] = f.requests.map(({ body }) => body)
  assert.match(first.report.uuid, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
  assert.deepEqual(first, { ...discarded, app: 'desktop', report: {
    uuid: first.report.uuid, timestamp: '2026-12-14T23:59:59.900Z',
  } })
  assert.deepEqual([second, third], [first, first])
})

test('a replacement computer does not inherit a report that may have reached the old one', async () => {
  const f = fixture()
  f.replies.push(() => Promise.reject(new Error('reply lost')))
  f.running()
  f.track()
  await settle()
  f.host.local = { ...f.host.local!, computerId: 'replacement' }
  f.running()
  assert.equal(f.requests.length, 1)
  f.track()
  await settle()
  assert.equal(f.requests.length, 2)
  assert.notEqual(f.requests[0]?.body.report.uuid, f.requests[1]?.body.report.uuid)
})
