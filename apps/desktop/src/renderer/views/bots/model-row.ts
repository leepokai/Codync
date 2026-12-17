/** What a settings card's model row says after its agent's login: what runs (the model, its effort) and, where the
 *  row also sets the permissions (a bot's agent, the threads' agent), the mode it works in, as the phones' Agent row
 *  says it. The mode changes in the panel's footer; without it on the row, nothing in Settings shows where it is. */
export function fieldSummary(running: string, mode?: string | null): string {
  return [running, mode].filter(Boolean).join(' · ')
}
