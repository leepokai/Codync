/** A count in a few characters: 812, 42.3k, 1.2M (a subagent's tokens, a thread's context). */
export function compactCount(n: number): string {
  if (n < 1000) return String(n)
  const [div, unit] = n < 1_000_000 ? [1000, 'k'] : [1_000_000, 'M']
  const tenths = Math.round(n / (div / 10))
  return `${tenths < 1000 ? tenths / 10 : Math.round(n / div)}${unit}`
}
