import { resolve } from 'node:path'
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

// The website's live demo: the renderer on an in-memory host (src/renderer/demo), served by
// web/ at /demo/desktop/. Separate from the Electron build (electron.vite.config.ts).
// `--mode screenshots` builds the same page for the UI screenshots (e2e/screenshots), in the browser's own color
// scheme and with the symbols left out: they are read from web/public/demo/desktop, as `npm run icons` needs a Mac.
// Not into out/, which the packaged app takes whole (electron-builder.yml).
// The website is dark: its demo always uses the app's dark palette (bridge.ts answers matchMedia).
const alwaysDark: Plugin = {
  name: 'codync-demo-dark',
  enforce: 'pre',
  transform: (code, id) => (id.endsWith('.css') ? code.replaceAll('@media (prefers-color-scheme: dark)', '@media all') : null),
}

export default defineConfig(({ mode }) => {
  const screenshots = mode === 'screenshots'
  return {
    root: resolve('src/renderer/demo'),
    publicDir: screenshots ? false : resolve('src/renderer/public'),
    // Absolute, so assets resolve however the host serves the page (folder URL or index.html).
    base: '/demo/desktop/',
    resolve: { alias: { '@shared': resolve('src/shared') } },
    plugins: [react(), !screenshots && alwaysDark],
    build: { outDir: resolve(screenshots ? 'test-results/screenshots-build' : '../../web/public/demo/desktop'), emptyOutDir: true, chunkSizeWarningLimit: 1500 },
  }
})
