// Self-check for the edit guard hook: node tools/hooks/edit-guard-test.mjs
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { generatedFile } from './edit-guard.mjs'

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

check(generatedFile('/repo/apps/Codync.xcodeproj/project.pbxproj'), 'refuses the pbxproj')
check(!generatedFile('/repo/apps/project.yml'), 'allows project.yml')

const hook = fileURLToPath(new URL('./edit-guard.mjs', import.meta.url))
const call = (file_path) => spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Edit', tool_input: { file_path } }), encoding: 'utf8' })
let r = call('/repo/apps/Codync.xcodeproj/project.pbxproj')
check(r.status === 2 && r.stderr.includes('project.yml'), `hook blocks with the fix: ${r.status} ${r.stderr}`)
r = call('/repo/README.md')
check(r.status === 0, `hook passes other files: ${r.status}`)

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('edit guard: all checks passed')
