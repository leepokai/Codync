import { useSyncExternalStore } from 'react'

interface Metrics {
  w: number
  h: number
  baseline: number
}

// SF Symbols masks exported at build time on macOS (tools/export-symbols.swift); elsewhere
// (Linux, Windows) the Lucide fallbacks draw instead.
let manifest: Record<string, Metrics> | null = null
const listeners = new Set<() => void>()
if (window.codync?.platform === 'darwin') {
  void fetch(`${import.meta.env.BASE_URL}symbols/manifest.json`)
    .then((r) => (r.ok ? r.json() : {}))
    .then((m: Record<string, Metrics>) => {
      manifest = m
      for (const l of listeners) l()
    })
    .catch(() => {
      manifest = {}
      for (const l of listeners) l()
    })
} else {
  manifest = {}
}

export function useManifest() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => void listeners.delete(l)
    },
    () => manifest,
  )
}
