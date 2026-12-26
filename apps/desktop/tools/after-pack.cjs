// electron-builder runs this once an app's folder is laid out, before it is signed and packed.
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { installerTexts, writeReasons } = require('./package-texts.cjs')

module.exports = ({ appOutDir, electronPlatformName, packager }) => {
  if (electronPlatformName === 'darwin') writeReasons(packager.getResourcesDir(appOutDir), packager.platformSpecificBuildOptions.extendInfo)
  if (electronPlatformName === 'win32') {
    // resources/installer.nsh includes it.
    writeFileSync(join(packager.projectDir, 'build/installer-texts.nsh'), installerTexts(readFileSync(join(packager.projectDir, 'resources/installer.nsh'), 'utf8')))
    // NSIS's bundled decoder skips executable blocks using modern 7z ARM64/BCJ2 filters.
    // Use its supported single-stream BCJ filter for both release and local Windows installers.
    process.env.ELECTRON_BUILDER_7Z_FILTER = 'BCJ'
  }
}
