// Only this CI package opts into the signed Dev feed. Local builds keep their plain version.
const dev = require('./dev-builder.cjs')
const { version } = require('../package.json')
const { GITHUB_RUN_ID: run, GITHUB_RUN_ATTEMPT: attempt, GITHUB_RUN_NUMBER: build } = process.env
if (![run, attempt, build].every(value => /^[1-9]\d*$/.test(value))) throw new Error('Missing CI build identity')
const mac = { ...dev.mac }
delete mac.timestamp
module.exports = {
  ...dev,
  forceCodeSigning: true,
  extraMetadata: { ...dev.extraMetadata, version: `${version}-dev.${run}.${attempt}` },
  extraResources: [...dev.extraResources, { from: 'resources/dev-update.yml', to: 'app-update.yml' }],
  mac: { ...mac, target: [{ target: 'dir', arch: 'universal' }], bundleVersion: `${build}.${attempt}`, bundleShortVersion: version },
}
