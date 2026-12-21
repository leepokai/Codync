import { useEffect, useState } from 'react'
import { Button, CardForm, CardSection, Spinner, Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { errorText } from '../../lib/error-text'
import { useTr } from '../../lib/use-language'
import type { ImportResult, ImportSource, MemoryStore } from '../../store/memory-store'
import { ErrorText, useBusyAction } from '../marketplace/pieces'
import { importGroups, importKey, pickedAtFirst, skipReason } from './memory-edits'

/** Brings Claude Code's notes for this bot's folders into its memory: each source's notes by type, the ones to bring
 * picked, then what came in and what was skipped and why. */
export function MemoryImportSheet({ memory, rememberPerson }: { memory: MemoryStore; rememberPerson: boolean }) {
  const tr = useTr()
  const [sources, setSources] = useState<ImportSource[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const [result, setResult] = useState<ImportResult | null>(null)
  const { busy, error, run } = useBusyAction()
  useEffect(() => {
    memory.importSources().then((found) => {
      setSources(found)
      setPicked(new Set(found.flatMap((s) => s.notes.filter((n) => pickedAtFirst(n, rememberPerson)).map((n) => importKey(s.folder, n.file)))))
    }, (e: unknown) => setLoadError(errorText(e)))
  }, [memory, rememberPerson])

  const toggle = (key: string, on: boolean) => {
    const next = new Set(picked)
    if (on) next.add(key)
    else next.delete(key)
    setPicked(next)
  }
  const bring = async () => {
    const files = (sources ?? []).flatMap((s) => s.notes.filter((n) => picked.has(importKey(s.folder, n.file))).map((n) => ({ folder: s.folder, file: n.file })))
    const done = await run('import', () => memory.importNotes(files))
    if (done) setResult(done)
  }
  const action = result || !sources?.length ? null : busy ? <Spinner />
    : <Button disabled={picked.size === 0} onClick={() => void bring()}>
      <Text>{tr('Import {count}').replaceAll('{count}', () => String(picked.size))}</Text>
    </Button>

  return <SheetPage>
    <ModalHeader icon="square.and.arrow.down" title={tr('Import from Claude Code')} trailing={action} />
    <CardForm>
      {loadError || error ? <CardSection><ErrorText text={loadError ?? error ?? ''} /></CardSection> : null}
      {result ? <CardSection>
        <Text weight="semibold">{tr('Imported {count}, skipped {skipped}')
          .replaceAll('{count}', () => String(result.imported.length)).replaceAll('{skipped}', () => String(result.skipped.length))}</Text>
        {result.skipped.map((s) => <VStack key={s.file} gap={2}>
          <Text mono>{s.file}</Text>
          <Text size="caption" tone="secondary">{tr(skipReason(s.reason))}</Text>
        </VStack>)}
      </CardSection>
        : !sources ? loadError ? null : <CardSection><p className="memory-muted tw:text-secondary">{tr('Loading…')}</p></CardSection>
        : !sources.length ? <div className="memory-empty tw:flex tw:flex-col tw:items-center tw:gap-2 tw:py-4.5 tw:px-3 tw:text-center tw:text-secondary tw:[line-height:1.45]">
          <Icon name="brain" size={20} color="var(--tertiary)" />
          <span>{tr("Claude Code has no memory for this bot's folders.")}</span>
        </div>
        : sources.map((source) => <CardSection key={source.folder} title={<Text as="h3" size="body" weight="semibold" tone="text">{source.folder}</Text>}>
          {importGroups(source.notes).flatMap((group) => [
            <Text key={group.type} size="caption" weight="semibold" tone="secondary">{tr(group.title)}</Text>,
            ...group.notes.map((note) => {
              const key = importKey(source.folder, note.file)
              return <Switch key={key} on={picked.has(key)} onChange={(on) => toggle(key, on)} className="memory-import-row tw:text-start">
                <VStack gap={2}>
                  <Text>{note.description}</Text>
                  <Text size="caption" tone="secondary">
                    {note.imported ? `${tr('Imported')} · ` : ''}{tr('{tokens} tokens').replaceAll('{tokens}', () => String(note.tokens))} · → {note.as}
                  </Text>
                </VStack>
              </Switch>
            }),
          ])}
        </CardSection>)}
    </CardForm>
  </SheetPage>
}
