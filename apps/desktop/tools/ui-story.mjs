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
const questions = ({ bots, threads, plans, files }, { connectors, skills, workflows, runs }) => [
  ...['accessRequests', 'agentGear', 'botComputers', 'cloudStatus', 'composioStatus', 'composioToolkits', 'connectors', 'credentialLogins', 'credentialStatus', 'devices', 'lastPlainThread', 'listDirs', 'marketConnectors', 'marketSkills', 'mcpClients', 'memoryImportSources', 'networkView', 'olderThreads', 'pairingRequests', 'routineSchedule', 'screenStatus', 'skills', 'startCall', 'usage', 'voiceStatus', 'workflows'].map((method) => [method, {}]),
  ...['claude', 'codex'].flatMap((backend) => ['agentInstall', 'agentMcp', 'agentModels'].map((method) => [method, { backend }])),
  ...bots.filter((bot) => bot.kind !== 'group').flatMap(({ id }) => [['botSandbox', { botId: id }], ['library', { botId: id }], ['memory', { botId: id }], ['routines', { botId: id }]]),
  ...bots.map(({ id }) => ['history', { botId: id }]),
  ...['MEMORY.md', 'projects/release.md'].map((file) => ['memoryFile', { file }]),
  ...threads.map((threadId) => ['threadEntries', { threadId }]),
  ...plans.map((taskId) => ['readPlan', { taskId }]),
  ...connectors.map((id) => ['connectorDetails', { id }]),
  ...skills.map((id) => ['skillDetails', { id }]),
  ...workflows.flatMap((id) => [['workflow', { id }], ['workflowRuns', { id }]]),
  ...runs.map((runId) => ['workflowRun', { runId }]),
  ...files,
]

/** The attachments, shared files and artifacts in the chats, each as the call that reads it. */
const filesOf = (entries) => entries.flatMap(({ data }) => [
  ...(data.attachments ?? []).map(({ id }) => ['readUpload', { uploadId: id }]),
  ...(data.files ?? []).map(({ id }) => ['readFile', { fileId: id }]),
  ...(data.artifact ? [['readArtifact', { artifactId: data.artifact.id }]] : []),
])

async function said(host) {
  const lines = []
  const stop = host.subscribe(0, (line) => lines.push(JSON.parse(line)))
  await new Promise((done) => setTimeout(done, 5))
  stop()
  return lines
}

/** The whole file: each computer's `hello`, its events from the start, and its answers. */
export async function story() {
  const [{ FakeHost }, screens] = await Promise.all(['src/renderer/demo/fake-host.ts', 'src/renderer/demo/screens.ts'].map(load))
  const clock = Date.now
  Date.now = () => screens.NOW
  try {
    const computers = []
    for (const computer of screens.computers) {
      const host = new FakeHost(screens.VERSION, computer, screens)
      const events = await said(host)
      const bots = events.flatMap((event) => (event.type === 'bot' ? [event.bot] : []))
      const ids = async (method) => (await host.call(method, {}))
      const workflows = (await ids('workflows')).workflows.map(({ id }) => id)
      const tasks = bots.flatMap((bot) => bot.work)
      const asked = questions(
        { bots, threads: tasks.flatMap((task) => task.thread ?? []), plans: tasks.filter((task) => task.planDoc).map((task) => task.id), files: filesOf(events.flatMap((event) => (event.type === 'entry' ? [event.entry] : []))) },
        {
          connectors: (await ids('connectors')).items.map(({ id }) => id), skills: (await ids('skills')).items.map(({ id }) => id), workflows,
          runs: (await Promise.all(workflows.map((id) => host.call('workflowRuns', { id })))).flatMap(({ runs }) => runs.map(({ id }) => id)),
        },
      )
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
