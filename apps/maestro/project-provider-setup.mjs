// The computer's side of `project-provider.yaml`: a project whose opencode.jsonc sets up a provider the way OpenCode's
// guide writes one, and a bot for each phone on that provider's model. In OpenCode's place runs
// host/tests/fixtures/refusing_model_agent.py, which has the models of the opencode.jsonc in the folder it works in and
// refuses any other. A flow's script can't write files, so this runs before the Maestro run and stays up; Ctrl-C deletes
// the bots and the project.
//   node apps/maestro/project-provider-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" &
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { api, leavingNothing } from './setup-host.mjs'

const agent = resolve(import.meta.dirname, '../../host/tests/fixtures/refusing_model_agent.py')
const folder = mkdtempSync(join(tmpdir(), 'codync-project-provider-'))
const bots = []
leavingNothing(async () => {
  for (const botId of bots) await api('deleteBot', { botId }).catch(() => {})
  rmSync(folder, { recursive: true, force: true })
})

// The chat names the project by its folder.
const project = join(folder, 'company-app')
mkdirSync(project)
writeFileSync(join(project, 'opencode.jsonc'), `{
  "providers": {
    "company": {
      "settings": { "baseURL": "https://gateway.example.com/v1" }, // ours
      "models": { "coder": { "modelID": "upstream/coder-v2" }, },
    },
  },
}
`)
// The flow opens "Project provider ios" / "Project provider android" by the phone's platform.
for (const platform of ['ios', 'android']) {
  const { bot } = await api('createBot', {
    name: `Project provider ${platform}`, backend: 'opencode', command: `python3 -X utf8 -u '${agent}'`, model: 'company/coder',
    projects: [project], connectors: [], skills: [], notify: false, fallbacks: [],
  })
  bots.push(bot.id)
}
console.log('ready')
// Stay up until the runner stops it.
setInterval(() => {}, 1 << 30)
