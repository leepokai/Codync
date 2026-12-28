// A single conditional write switches the installer and the updater together.
import { execFileSync } from 'node:child_process'
import { createHash, sign } from 'node:crypto'
import { createReadStream, readFileSync, statSync, writeFileSync } from 'node:fs'
import { compareMacBuilds, isMacBuild, macFiles, macPrefix, macTip, readMacRelease } from '../apps/desktop/src/shared/mac-release.ts'

const { DEV_MAC_UPDATE_SIGNING_KEY: key, GITHUB_RUN_ID: run, GITHUB_RUN_ATTEMPT: attempt } = process.env
delete process.env.DEV_MAC_UPDATE_SIGNING_KEY
const version = JSON.parse(readFileSync('apps/desktop/package.json')).version + `-dev.${run}.${attempt}`
if (!isMacBuild(version) || !key) throw new Error('missing Dev release identity')
const endpoint = 'https://86e54cb705d376990d1aad6bbda2c553.r2.cloudflarestorage.com'
function aws(command, ...args) {
  const output = execFileSync('aws', ['s3api', command, '--endpoint-url', endpoint, '--bucket', 'codync-releases-dev', '--output', 'json', ...args], { encoding: 'utf8' })
  return JSON.parse(output || '{}')
}
async function digest(file, algo, encoding) {
  const hash = createHash(algo)
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  return hash.digest(encoding)
}

const tips = aws('list-objects-v2', '--prefix', macTip).Contents ?? []
const current = tips.find(item => item.Key === macTip)
let previous = []
if (current) {
  aws('get-object', '--key', macTip, '--if-match', current.ETag, 'previous.json')
  const old = await readMacRelease(readFileSync('previous.json', 'utf8'))
  if (compareMacBuilds(version, old.version) <= 0) throw new Error('stale Mac build')
  previous = [old.version, ...old.previous].slice(0, 2)
} else if (aws('list-objects-v2', '--prefix', 'macos/builds/', '--max-items', '1').Contents?.length) {
  throw new Error('Missing Mac tip with existing history')
}
const [dmg, zip] = macFiles
for (const file of [dmg, zip]) writeFileSync(file + '.sha256', await digest(file, 'sha256', 'hex') + '  ' + file + '\n')
const payload = JSON.stringify({
  channel: 'codync-dev-macos', version, previous, releaseDate: new Date().toISOString(),
  size: statSync(zip).size, sha512: await digest(zip, 'sha512', 'base64'), dmgSha256: await digest(dmg, 'sha256', 'hex'),
})
const envelope = JSON.stringify({ payload, signature: sign(null, Buffer.from(payload), key).toString('base64') })
await readMacRelease(envelope)
writeFileSync('tip.json', envelope)
for (const file of macFiles) {
  const name = macPrefix(version) + file
  aws('put-object', '--key', name, '--body', file, '--if-none-match', '*', '--content-md5', await digest(file, 'md5', 'base64'),
    '--content-type', file.endsWith('.sha256') ? 'text/plain' : 'application/octet-stream')
  if (aws('head-object', '--key', name).ContentLength !== statSync(file).size) throw new Error('incomplete upload')
}
aws('put-object', '--key', macTip, '--body', 'tip.json', '--content-type', 'application/json', '--cache-control', 'no-store',
  ...current ? ['--if-match', current.ETag] : ['--if-none-match', '*'])
console.log(payload)
