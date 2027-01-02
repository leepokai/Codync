// The demo's story as what its two hosts say and answer, for the phones' UI screenshots (docs/guides/ui-screenshots.md):
// `node tools/ui-story.mjs` writes docs/reference/fixtures/ui-story.json again after the story changed.
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { runnerImport } from 'vite'

const root = resolve(import.meta.dirname, '..')
const file = resolve(root, '../../docs/reference/fixtures/ui-story.json')
const load = async (path) => (await runnerImport(join(root, path), { root, configFile: false, logLevel: 'error', resolve: { alias: { '@shared': join(root, 'src/shared') } } })).module

/** Every method a phone reads with, once per thing it can ask it about. */
const questions = ({ bots, browsers, threads, tasks, plans, files, notes, hooks, connectors, skills, offered, workflows, runs }) => [
  ...['accessRequests', 'agentGear', 'botComputers', 'cloudStatus', 'composioStatus', 'composioToolkits', 'connectors', 'credentialLogins', 'credentialStatus', 'devices', 'groupBots', 'lastPlainThread', 'listDirs', 'marketConnectors', 'marketSkills', 'mcpClients', 'memoryImportSources', 'networkView', 'olderThreads', 'pairingRequests', 'rewindPoint', 'routineSchedule', 'screenStatus', 'skills', 'startCall', 'usage', 'voiceStatus', 'workflows'].map((method) => [method, {}]),
  ...['claude', 'codex'].flatMap((backend) => ['agentInstall', 'agentMcp', 'agentModels'].map((method) => [method, { backend }])),
  ...bots.filter((bot) => bot.kind !== 'group').flatMap(({ id }) => [['botSandbox', { botId: id }], ['library', { botId: id }], ['memory', { botId: id }], ['routines', { botId: id }]]),
  ...bots.map(({ id }) => ['history', { botId: id }]),
  ...['MEMORY.md', ...notes].map((file) => ['memoryFile', { file }]),
  ...threads.flatMap((threadId) => [['threadEntries', { threadId }], ['refreshThreadPr', { threadId }]]),
  ...tasks.map((taskId) => ['taskWords', { taskId }]),
  // The picture to who hasn't seen it, then that nothing changed.
  ...browsers.flatMap((botId) => [['browserFrame', { botId, after: 0 }], ['browserFrame', { botId }]]),
  ...plans.map((taskId) => ['readPlan', { taskId }]),
  ...hooks.map(({ botId, id }) => ['routineWebhook', { botId, id }]),
  ...connectors.map((id) => ['connectorDetails', { id }]),
  ...skills.map((id) => ['skillDetails', { id }]),
  ...offered.map((source) => ['skillDetails', { source }]),
  ...workflows.flatMap((id) => [['workflow', { id }], ['workflowRuns', { id }], ['workflowRun', { id }]]),
  ...runs.map((runId) => ['workflowRun', { runId }]),
  ...files,
]

/** The attachments, shared files, artifacts and voice calls in the chats, each as the call that reads it. */
const filesOf = (entries) => entries.flatMap(({ data }) => [
  ...(data.attachments ?? []).map(({ id }) => ['readUpload', { uploadId: id }]),
  ...(data.files ?? []).map(({ id }) => ['readFile', { fileId: id }]),
  ...(data.artifact ? [['readArtifact', { artifactId: data.artifact.id }]] : []),
  ...(data.call ? [['callEntries', { callId: data.call }]] : []),
])

async function said(host) {
  const lines = []
  const stop = host.subscribe(0, (line) => lines.push(JSON.parse(line)))
  await new Promise((done) => setTimeout(done, 5))
  stop()
  return lines
}

/** The whole file: each computer's `hello`, its events from the start, and its answers. */
async function story() {
  const [{ FakeHost }, screens] = await Promise.all(['src/renderer/demo/fake-host.ts', 'src/renderer/demo/screens.ts'].map(load))
  const clock = Date.now
  Date.now = () => screens.NOW
  try {
    const computers = []
    for (const computer of screens.computers) {
      const host = new FakeHost(screens.VERSION, computer, screens)
      const events = await said(host)
      const bots = events.flatMap((event) => (event.type === 'bot' ? [event.bot] : []))
      const tasks = bots.flatMap((bot) => bot.work)
      const ids = async (method, list = 'items', key = 'id', body = {}) => (await host.call(method, body))[list].map((item) => item[key])
      const memories = await Promise.all(bots.filter((bot) => bot.kind !== 'group').map(({ id }) => host.call('memory', { botId: id })))
      const routines = (await host.call('routines', {})).routines.filter(({ botId }) => bots.some(({ id }) => id === botId))
      const workflows = await ids('workflows', 'workflows')
      const asked = questions({
        bots,
        browsers: tasks.flatMap(({ thread }) => (screens.hello.browser.open.some(({ botId }) => botId === thread) ? [thread] : [])),
        threads: tasks.flatMap((task) => task.thread ?? []),
        tasks: tasks.map((task) => task.id),
        plans: tasks.filter((task) => task.planDoc).map((task) => task.id),
        files: filesOf(events.flatMap((event) => (event.type === 'entry' ? [event.entry] : []))),
        notes: [...new Set(memories.flatMap((memory) => memory.files.bot.files.map(({ name }) => name)))],
        hooks: routines.filter(({ triggers }) => triggers.some(({ type }) => type === 'webhook')),
        connectors: await ids('connectors'),
        skills: await ids('skills'),
        offered: await ids('marketSkills', 'items', 'source'),
        workflows,
        // One run is told in full: the one waiting for the user.
        runs: (await Promise.all(workflows.map((id) => ids('workflowRuns', 'runs', 'id', { id })))).flat(),
      })
      const answers = []
      for (const [method, body] of asked) answers.push({ method, body, result: await host.call(method, body) })
      // What only the phones read. They are never too old for this host.
      const hello = { minApp: '0.0.0', screen: await host.call('screenStatus', {}) }
      for (const { method, result } of answers) if (method === 'memory') result.files.cap = 2_000
      computers.push({ hello: { ...(await host.call('hello', {})), ...hello }, events: events.map((event) => (event.type === 'hello' ? { ...event, ...hello, catchUp: events.length - 1 } : event)), answers })
    }
    return { now: screens.NOW, computers }
  } finally {
    Date.now = clock
  }
}

const written = (value) => `${JSON.stringify(value, null, 1)}\n`
/** Whether the committed file is the story as it is now. */
export const current = async () => readFileSync(file, 'utf8') === written(await story())

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  writeFileSync(file, written(await story()))
  console.log(file)
}
