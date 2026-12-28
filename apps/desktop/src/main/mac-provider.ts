import updater, { type UpdateInfo } from 'electron-updater'
import type { ProviderRuntimeOptions } from 'electron-updater/out/providers/Provider'
import { macOrigin, macPrefix, macTip, readMacRelease } from '../shared/mac-release'

export class MacDevProvider extends updater.Provider<UpdateInfo> {
  constructor(_options: unknown, _updater: unknown, runtime: ProviderRuntimeOptions) {
    super(runtime)
  }

  async getLatestVersion() {
    const raw = await this.httpRequest(new URL(`${macOrigin}/${macTip}`), { 'Cache-Control': 'no-cache' })
    const { version, sha512, size, releaseDate } = await readMacRelease(raw ?? '')
    const path = `${macOrigin}/${macPrefix(version)}Codync-Dev.zip`
    return { version, sha512, releaseDate, path, files: [{ url: path, sha512, size }] }
  }

  resolveFiles(info: UpdateInfo) {
    return info.files.map(file => ({ url: new URL(file.url), info: file }))
  }
}
