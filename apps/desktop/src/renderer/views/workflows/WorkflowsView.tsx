import { WorkflowScriptEditor, type ScriptDraft } from './WorkflowScriptEditor'
import { TextInput } from '../../components/Primitives'
import { useContext, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { Screen } from '@shared/analytics'
import { appFormat } from '@shared/app-format'
import { Button, IconButton } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { prefs, usePref } from '../../lib/prefs'
import { WindowBarSlots } from '../WindowBar'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { StepActivity, StepDuration } from './StepActivity'
import { moveWorkflowFile, createWorkflow, deleteWorkflow, fetchWorkflow, fetchWorkflowRun, renameWorkflow, restoreWorkflowVersion, retryWorkflowStep, runWorkflowStep, saveWorkflowGraph, saveWorkflowScript, setWorkflowEnabled, startWorkflowRun, stopWorkflowRun, stopWorkflowStep, decideWorkflowStep, workflowRuns, workflowVersion, workflowVersions } from './api'
import { UndoStack } from './history'
import { isWorkflowPinned, pinWorkflow } from './pins'
import { GraphSaver, type FlushResult } from './save'
import { WorkflowCanvas } from './WorkflowCanvas'
import { reviewBots, WorkflowReview } from './WorkflowReview'
import { WorkflowLocation } from './WorkflowLocation'
import { WorkflowHud } from './WorkflowHud'
import { WorkflowChat } from './WorkflowChat'
import { ChatSidePanel, useSidePanelWidth } from '../chat/ChatSidePanel'
import type { BotRef } from '../../lib/bot-ref'
import type { RosterItem } from '../../store/app-model'
import { replaceNode } from './edit'
import { cloneGraphNewIds, copyTitle, emptyGraph, latestStepByNode, runStatusLabel, stepTitle, type Graph, type Node as WorkflowNode, type RunDetail, type RunSummary, type WorkflowDetail, type WorkflowStep, type WorkflowVersion } from './workflow'
import './workflows.css'

/** What the canvas keeps beside the chat. */
const CANVAS_MIN = 320

type Phase = 'begin' | 'change' | 'end' | 'text'

/** What the page's list asks the canvas for: a workflow to show, or a new one. A new object each time, so asking again counts. */
export type WorkflowFocus = { id: string } | { create: true }

/**
 * One computer's workflow on the canvas. `focus`: what the list asked for, done once (`onFocused` lets it go);
 * `shown`: the workflow shown here last, to show again; `onShown`: the workflow shown, for the list.
 * `roster` and `openChat`: the bots the chat beside the canvas can be with, and where a bot's chat opens.
 */
export function WorkflowsView({ focus, onFocused, shown: lastShown, onShown, roster, openChat }: {
  focus: WorkflowFocus | null
  onFocused: () => void
  shown: string | null
  onShown: (id: string | null) => void
  roster: RosterItem[]
  openChat: (ref: BotRef) => void
}) {
  const store = useStore()
  const tr = useTr()
  useModel(store)
  const [selected, setSelected] = useState<string | null>(() =>
    focus && 'id' in focus ? focus.id : store.workflows.some((w) => w.id === lastShown) ? lastShown : null)
  const [undoable, setUndoable] = useState({ undo: false, redo: false })
  const [graph, setGraph] = useState<Graph>(emptyGraph())
  const [reload, setReload] = useState(0)
  const [ready, setReady] = useState(false)
  const [notice, setNotice] = useState<string | null>(null)
  const [runs, setRuns] = useState<RunSummary[]>([])
  const [hasMore, setHasMore] = useState(false)
  const [liveRun, setLiveRun] = useState<RunDetail | null>(null)
  const [viewed, setViewed] = useState<RunDetail | null>(null)
  const [versions, setVersions] = useState<WorkflowVersion[]>([])
  const [versionGraph, setVersionGraph] = useState<Graph | null>(null)
  const [versionLabelText, setVersionLabelText] = useState<string | null>(null)
  const [previewId, setPreviewId] = useState<string | null>(null)
  const [solo, setSolo] = useState<WorkflowStep[]>([])
  const [renaming, setRenaming] = useState(false)
  const [name, setName] = useState('')
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [review, setReview] = useState<WorkflowDetail | null>(null)
  const [savingScript, setSavingScript] = useState(false)
  const [draft, setDraft] = useState<ScriptDraft | null>(null)
  const [pathDetail, setPathDetail] = useState<WorkflowDetail | null>(null)
  const [scriptText, setScriptText] = useState('')
  const [source, setSource] = useState<'graph' | 'script'>('graph')
  const [now, setNow] = useState(() => Date.now())
  const [chrome, setChrome] = useState(true)
  const graphRef = useRef(graph)
  const dirtyRef = useRef(false)
  const hold = useRef(false)
  const history = useRef(new UndoStack<Graph>())
  const saver = useRef<GraphSaver | null>(null)
  const saveTimer = useRef<number | null>(null)
  const textTimer = useRef<number | null>(null)
  const textOpen = useRef(false)
  const inflight = useRef<Promise<FlushResult> | null>(null)
  const previewRef = useRef<WorkflowVersion | null>(null)
  const runIdRef = useRef<string | null>(null)
  const followRef = useRef(true)
  graphRef.current = graph
  const bar = useContext(WindowBarSlots)
  const [chatOpen, setChatOpen] = usePref(prefs.workflowChatOpen)
  const [chatWidth, setChatWidth] = usePref(prefs.detailsPanelWidth)
  const page = useRef<HTMLDivElement>(null)
  const chatPanel = useSidePanelWidth(page, CANVAS_MIN, chatWidth)
  const chatting = chatOpen && !!selected && store.buildsWorkflowsInThreads

  const summary = store.workflows.find((item) => item.id === selected) ?? null
  const native = selected?.startsWith('claude:')
  const historical = viewed !== null && versionGraph === null
  const shown = versionGraph ?? (viewed && historical ? viewed.graph : graph)
  const paths = !historical && !versionGraph && pathDetail?.id === selected && pathDetail?.revision === summary?.revision ? pathDetail?.preview : undefined
  const steps = [...(historical ? viewed.steps : liveRun?.steps ?? []), ...solo]
  const live = !!liveRun && (liveRun.status === 'running' || liveRun.status === 'approval' || liveRun.status === 'stopping')
  const screen: Screen = !selected ? 'workflows' : native || versionGraph || historical ? 'workflowRun' : 'workflowEditor'
  useScreenViewed(screen, selected)

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [])

  useEffect(() => {
    if (!focus) return
    onFocused()
    if ('create' in focus) void create()
    else open(focus.id)
  }, [focus])

  useEffect(() => onShown(selected), [selected])

  useEffect(() => {
    if (hold.current || selected || !store.workflows.length) return
    setSelected(store.workflows[0]!.id)
  }, [store.workflows, selected])

  useEffect(() => {
    if (!store.workflowDeleted) return
    hold.current = true
    setSelected(null)
    setNotice(store.workflowDeleted)
    store.clearWorkflowDeleted()
  }, [store.workflowDeleted, store])

  const sync = (id: string | null, dirty: boolean) => {
    store.setWorkflowSession(id ? { id, dirty, runId: runIdRef.current, followLive: followRef.current } : null)
  }
  const noteHistory = () => setUndoable({ undo: history.current.canUndo, redo: history.current.canRedo })

  const adopt = (workflow: WorkflowDetail) => {
    const next = structuredClone(workflow.graph)
    graphRef.current = next
    setGraph(next)
    setPathDetail(workflow.preview ? workflow : null)
    setReady(true)
    dirtyRef.current = false
    history.current.clear()
    noteHistory()
    setVersionGraph(null)
    setVersionLabelText(null)
    setPreviewId(null)
    previewRef.current = null
    saver.current = new GraphSaver(workflow.revision, async (base, nextGraph) => saveWorkflowGraph(await store.ready(), workflow.id, base, nextGraph))
    setSource(workflow.source ?? 'graph')
    setScriptText(workflow.script ?? '')
    sync(workflow.id, false)
    store.upsertWorkflow(workflow)
    store.rememberWorkflowDetail(workflow)
  }

  useEffect(() => {
    if (!selected) {
      setReady(false)
      sync(null, false)
      return
    }
    let cancel = false
    setReady(false)
    setViewed(null)
    setSolo([])
    followRef.current = true
    void (async () => {
      try {
        const client = await store.ready()
        if (selected.startsWith('claude:')) {
          const { run } = await fetchWorkflowRun(client, selected)
          if (cancel) return
          runIdRef.current = selected
          setLiveRun(run)
          sync(selected, false)
          return
        }
        const { workflow } = await fetchWorkflow(client, selected, false)
        if (cancel) return
        adopt(workflow)
        const page = await workflowRuns(client, selected, 20)
        if (cancel) return
        setRuns(page.runs)
        setHasMore(page.hasMore)
        const open = page.runs.find((run) => run.status === 'running' || run.status === 'approval' || run.status === 'stopping')
        if (open) {
          const { run } = await fetchWorkflowRun(client, open.id)
          if (cancel) return
          runIdRef.current = run.id
          setLiveRun(run)
          sync(selected, dirtyRef.current)
        } else {
          runIdRef.current = null
          setLiveRun(null)
        }
      } catch (error) {
        if (!cancel && !store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
      }
    })()
    return () => { cancel = true }
  }, [selected, reload])

  useEffect(() => {
    const detail = store.workflowDetail
    if (!detail || detail.id !== selected || dirtyRef.current) return
    adopt(detail)
  }, [store.workflowDetailToken])

  useEffect(() => {
    const run = store.workflowRun
    if (!run) return
    // The run opened from history is a snapshot. Keep that snapshot current, or Stop
    // leaves it on "Waiting 0s" after the host has already finished.
    setViewed((current) => (current?.id === run.id ? run : current))
    if (!followRef.current) return
    if (runIdRef.current && run.id !== runIdRef.current) return
    runIdRef.current = run.id
    setLiveRun(run)
    setRuns((current) => upsertRun(current, run))
    sync(selected, dirtyRef.current)
  }, [store.workflowRun])

  useEffect(() => {
    const step = store.workflowSoloStep
    if (step) setSolo((current) => current.map((item) => (item.id === step.id ? step : item)))
  }, [store.workflowSoloStep])

  useEffect(() => () => store.setWorkflowSession(null), [store])

  const applyFlush = (result: FlushResult): 'ok' | 'failed' | 'conflict' => {
    if (result.status === 'conflict') {
      adopt(result.workflow)
      setNotice('This workflow was edited somewhere else')
      return 'conflict'
    }
    if (result.status === 'failed') {
      setNotice(result.error instanceof Error ? result.error.message : String(result.error))
      return 'failed'
    }
    if (result.status === 'saved') {
      dirtyRef.current = false
      sync(selected, false)
      if (result.workflow) {
        setPathDetail(result.workflow.preview ? result.workflow : null)
        store.upsertWorkflow(result.workflow)
        setScriptText(result.workflow.script ?? '')
      }
    }
    return 'ok'
  }

  const settle = async (): Promise<'ok' | 'failed' | 'conflict'> => {
    const current = saver.current
    if (!current) return 'ok'
    if (saveTimer.current) window.clearTimeout(saveTimer.current)
    if (inflight.current) return applyFlush(await inflight.current)
    const pending = current.flush(graphRef.current)
    inflight.current = pending
    const result = await pending.finally(() => { if (inflight.current === pending) inflight.current = null })
    return applyFlush(result)
  }

  const schedule = () => {
    if (saveTimer.current) window.clearTimeout(saveTimer.current)
    saveTimer.current = window.setTimeout(() => void settle(), 400)
  }

  const edit = (next: Graph, phase: Phase) => {
    if (versionGraph || viewed) return
    if (phase === 'begin' || (phase === 'text' && !textOpen.current)) {
      history.current.push(structuredClone(graphRef.current))
      noteHistory()
    }
    if (phase === 'text') {
      textOpen.current = true
      if (textTimer.current) window.clearTimeout(textTimer.current)
      textTimer.current = window.setTimeout(() => { textOpen.current = false }, 400)
    }
    graphRef.current = next
    setGraph(next)
    dirtyRef.current = true
    saver.current?.mark(next)
    sync(selected, true)
    if (phase === 'end' || phase === 'text') schedule()
  }

  // Only trigger settings belong to the saved graph. Keep its original coordinates.
  const editTrigger = ({ id, fields, schedule }: WorkflowNode) => {
    edit(replaceNode(graphRef.current, id, (node) => ({ ...node, fields, schedule })), 'text')
  }

  const restoreGraph = (next: Graph) => {
    graphRef.current = next
    setGraph(next)
    dirtyRef.current = true
    saver.current?.mark(next)
    sync(selected, true)
    schedule()
  }

  const undo = () => {
    const previous = history.current.undo(structuredClone(graphRef.current))
    if (previous) restoreGraph(previous)
    noteHistory()
  }
  const redo = () => {
    const next = history.current.redo(structuredClone(graphRef.current))
    if (next) restoreGraph(next)
    noteHistory()
  }

  const create = async () => {
    try {
      const { workflow } = await createWorkflow(await store.ready(), 'Workflow', emptyGraph())
      hold.current = false
      store.upsertWorkflow(workflow)
      setNotice(null)
      setSelected(workflow.id)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  function showStarted(started: RunDetail) {
    if (selected !== started.workflowId) return
    runIdRef.current = started.id
    followRef.current = true
    setViewed(null)
    setLiveRun(started)
    setRuns((current) => upsertRun(current, started))
    sync(selected, dirtyRef.current)
  }

  const run = async (fromNodeId?: string) => {
    if (!selected || await settle() !== 'ok') return
    try {
      if (source === 'script' && store.isLoopback) {
        const { workflow } = await fetchWorkflow(await store.ready(), selected)
        if (reviewBots(store, workflow).length) {
          setReview(workflow)
          return
        }
        // Without a picker, let the host check whether the script can run as saved.
      }
      const { run: started } = await startWorkflowRun(await store.ready(), selected, crypto.randomUUID(), fromNodeId)
      showStarted(started)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  const open = (id: string) => {
    const previous = selected
    void (async () => {
      if (previous && previous !== id && (await settle()) === 'failed') return
      hold.current = false
      setNotice(null)
      // An external edit may have prevented the initial load from registering a session.
      if (previous === id && !ready) setReload(value => value + 1)
      else setSelected(id)
    })()
  }
  const pinned = selected ? isWorkflowPinned(store.computer.id, selected) : false
  const stepMap = latestStepByNode(steps)
  const [unfolded, setUnfolded] = useState<Set<string>>(() => new Set())
  const visible = (step: WorkflowStep) => !step.foldedUnder || unfolded.has(step.foldedUnder)
  const details = (step: WorkflowStep) => {
    const counts = Object.entries(step.moreStates ?? {}).map(([state, count]) => count + ' ' + tr(runStatusLabel(state)))
    const open = unfolded.has(step.id)
    return <>
      <StepDuration step={step} />
      {counts.length ? <HStack gap={8}>
        <Button onClick={() => {
          const next = new Set(unfolded)
          if (open) next.delete(step.id)
          else next.add(step.id)
          setUnfolded(next)
        }}>{open ? 'Show less' : 'Show more'}</Button>
        <Text tone="secondary">{counts.join(' · ')}</Text>
      </HStack> : null}
    </>
  }
  if (native) {
    const observed = liveRun?.id === selected ? liveRun : null
    const issued = observed?.steps.filter(visible) ?? []
    return (
      <div className="workflow-observation" ref={page}>
        <VStack gap={12}>
          <Text weight="semibold">{summary?.title}</Text>
          <Text tone="secondary">{tr('Read only')}</Text>
          {notice ? <Text>{tr(notice)}</Text> : null}
          {observed ? <Text>{tr(runStatusLabel(observed.status))}</Text> : null}
          {issued.map((step, index) => (
            <VStack key={step.id} gap={4}>
              {/* eslint-disable-next-line interface/text -- phase title from the workflow author */}
              {step.phase && step.phase !== issued[index - 1]?.phase ? <Text weight="semibold">{step.phase}</Text> : null}
              <Text>{stepTitle(step, tr)}</Text>
              {details(step)}
              <Text tone="secondary">{step.agents?.join(' → ')} · {tr(runStatusLabel(step.status))}</Text>
            </VStack>
          ))}
        </VStack>
      </div>
    )
  }
  const calls = steps.filter((step) => visible(step) && step.nodeId.startsWith('call-') && !shown.nodes.some((node) => node.id === step.nodeId))

  return (
    <div className="workflows-page" ref={page}>
    <div className="workflows">
      {bar.end && selected && store.buildsWorkflowsInThreads ? createPortal(<IconButton title={chatting ? 'Hide chat' : 'Show chat'} icon="sidebar.right" size={28} onClick={() => setChatOpen(!chatOpen)} />, bar.end) : null}
      {chrome || !selected ? (
      <WorkflowHud
        location={ready && summary?.location && !previewId ? <WorkflowLocation key={summary.id} location={summary.location}
          fail={error => setNotice(error instanceof Error ? error.message : String(error))}
          move={async project => {
            if ((await settle()) !== 'ok' || !saver.current) return
            const current = saver.current
            const client = await store.ready()
            await moveWorkflowFile(client, summary.id, current.revision, project)
            const { workflow } = await fetchWorkflow(client, summary.id)
            if (saver.current === current && !dirtyRef.current) adopt(workflow)
          }} /> : null}
        title={summary?.title ?? ''}
        enabled={summary?.enabled ?? true}
        graph={ready ? shown : null}
        steps={[...stepMap.values()]}
        live={live}
        runs={runs}
        hasMore={hasMore}
        followLive={viewed === null}
        viewing={viewed}
        versions={versions}
        previewId={previewId}
        previewLabel={versionLabelText}
        pinned={pinned}
        notice={draft ? null : notice}
        scripted={source === 'script' && !paths}
        canUndo={undoable.undo}
        canRedo={undoable.redo}
        onUndo={undo}
        onRedo={redo}
        onRename={() => { setName(summary?.title ?? ''); setRenaming(true) }}
        onDuplicate={() => void duplicate()}
        onDelete={() => setConfirmDelete(true)}
        onPin={() => selected && pinWorkflow(store.computer.id, selected, !pinned)}
        onEnabled={(enabled) => void toggle(enabled)}
        onRun={() => void run()}
        onStop={() => void stop()}
        onLatest={() => { followRef.current = true; runIdRef.current = null; setViewed(null); sync(selected, dirtyRef.current) }}
        onRunOpen={(id) => void showRun(id)}
        onOlder={() => void older()}
        onLoadVersions={() => void loadVersions()}
        onPreview={(version) => void preview(version)}
        onShowCurrent={showCurrent}
        onRestore={() => void restore()}
        onScript={() => { void openScript() }}
        onShowHistory={() => void refreshRuns()}
      />
      ) : null}
      {selected && ready ? (
        <WorkflowCanvas
          workflowId={selected}
          graph={paths ? withTriggers(paths, shown) : shown}
          onTrigger={paths ? editTrigger : undefined}
          onSource={paths ? (line) => void openScript(line) : undefined}
          readOnly={!!paths || versionGraph !== null || historical}
          scripted={source === 'script'}
          ready={ready}
          steps={stepMap}
          now={now}
          onEdit={edit}
          onUndo={undo}
          onRedo={redo}
          onRun={() => void run()}
          onRunFrom={(nodeId) => void run(nodeId)}
          onRunStep={(nodeId) => void step(nodeId)}
          onRetry={(stepId) => void retry(stepId)}
          onDecide={(stepId, approved) => void decide(stepId, approved)}
          onStopStep={(stepId) => void haltStep(stepId)}
          onChrome={setChrome}
        />
      ) : selected ? <div className="workflow-viewport" /> : (
        <div className="workflow-empty">
          <VStack gap={8} align="center">
            {notice ? <Text tone="secondary">{tr(notice)}</Text> : null}
            {store.workflows.length === 0 ? <Text weight="semibold">{tr('No workflows yet')}</Text> : null}
            {store.workflows.length === 0 ? <Button onClick={() => void create()}>New workflow</Button> : null}
          </VStack>
        </div>
      )}
      {calls.length > 0 ? (
        <div className="workflow-calls">
          {calls.map((step, index) => (
            <VStack key={step.id} gap={4}>
              {/* eslint-disable-next-line interface/text -- the workflow author's own phase title */}
              {step.phase && step.phase !== calls[index - 1]?.phase ? <Text weight="semibold">{step.phase}</Text> : null}
              <Text>{stepTitle(step, tr)}</Text>
              {step.agents?.length ? <Text tone="secondary">{step.agents.join(' → ')}</Text> : null}
              {details(step)}
              {step.canRetry ? <Button onClick={() => void retry(step.id)}>Retry</Button> : null}
              {step.kind === 'agent' ? <StepActivity key={step.id} step={step} /> : null}
              {step.status === 'approval' ? (
                <HStack gap={8}>
                  <Button onClick={() => void decide(step.id, true)}>Approve</Button>
                  <Button onClick={() => void decide(step.id, false)}>Reject</Button>
                </HStack>
              ) : (
                <Text tone={runTone(step.status)}>{tr(runStatusLabel(step.status))}</Text>
              )}
            </VStack>
          ))}
        </div>
      ) : null}
      {review && selected === review.id ? <WorkflowReview workflow={review} close={() => setReview(null)} started={showStarted} /> : null}
      <Dialog open={renaming} title={tr('Rename')} actions={[{ title: 'Rename', action: () => void rename() }]} onClose={() => setRenaming(false)}>
        <TextInput className="workflow-input" data-autofocus aria-label={tr('Name')} value={name} onChange={(event) => setName(event.target.value)} />
      </Dialog>
      <Dialog open={confirmDelete} title={tr('Delete workflow')} actions={[{ title: 'Delete workflow', destructive: true, action: () => void remove() }]} onClose={() => setConfirmDelete(false)} />
      <Dialog open={draft !== null} cardClassName="workflow-script-dialog" title={tr('Script')} message={notice ? tr(notice) : undefined}
        actions={draft?.readOnly ? [] : [{ title: 'Save', disabled: savingScript, action: () => void saveScript() }]}
        cancel={savingScript ? null : 'Cancel'} onCancel={() => { setDraft(null); setNotice(null) }} onClose={() => {}}>
        {draft ? <WorkflowScriptEditor draft={draft} saving={savingScript} /> : null}
      </Dialog>
    </div>
      <ChatSidePanel open={chatting} filled={!chatPanel.beside} width={chatPanel.width} max={chatPanel.max} onResize={(w) => setChatWidth(chatPanel.dragged(w))}>
        {selected ? <WorkflowChat key={selected} workflowId={selected} roster={roster} openChat={openChat} /> : null}
      </ChatSidePanel>
    </div>
  )

  async function openScript(line?: number) {
    if (!selected) return
    if ((await settle()) !== 'ok' || !selected) return
    const id = selected
    try {
      const { workflow } = await fetchWorkflow(await store.ready(), id, false)
      if (selected !== id) return
      adopt(workflow)
      const text = workflow.script ?? ''
      setNotice(null)
      setDraft({ id, readOnly: workflow.location?.readOnly, revision: workflow.revision, source: text, text, line: workflow.revision === pathDetail?.revision ? line : undefined })
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function saveScript() {
    if (!selected || !saver.current) return
    const id = selected
    if (!draft || draft.readOnly || draft.id !== id || savingScript) return
    const current = saver.current
    setSavingScript(true)
    setNotice(null)
    try {
      if ((await settle()) !== 'ok' || saver.current !== current) return
      const result = await saveWorkflowScript(await store.ready(), id, draft.revision, draft.text)
      if (saver.current !== current) return
      adopt(result.workflow)
      if (result.ok) setDraft(null)
      else setNotice('This workflow was edited somewhere else')
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    } finally {
      setSavingScript(false)
    }
  }

  async function toggle(enabled: boolean) {
    if (!selected) return
    try {
      const { workflow } = await setWorkflowEnabled(await store.ready(), selected, enabled)
      store.upsertWorkflow(workflow)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function rename() {
    if (!selected) return
    setRenaming(false)
    const title = name.trim() || 'Workflow'
    try {
      const { workflow } = await renameWorkflow(await store.ready(), selected, title)
      store.upsertWorkflow(workflow)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function duplicate() {
    if (!selected || !summary) return
    try {
      const script = source === 'script' ? scriptText : undefined
      const { workflow } = await createWorkflow(await store.ready(), copyTitle(tr('Copy of {title}'), summary.title), cloneGraphNewIds(graphRef.current), script)
      store.upsertWorkflow(workflow)
      open(workflow.id)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function remove() {
    if (!selected) return
    setConfirmDelete(false)
    const id = selected
    try {
      await deleteWorkflow(await store.ready(), id)
      store.removeWorkflow(id)
      hold.current = true
      setSelected(null)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function showRun(id: string) {
    try {
      const { run: detail } = await fetchWorkflowRun(await store.ready(), id)
      setVersionGraph(null)
      setPreviewId(null)
      previewRef.current = null
      const open = detail.status === 'running' || detail.status === 'approval' || detail.status === 'stopping'
      if (open) {
        followRef.current = true
        runIdRef.current = detail.id
        setViewed(null)
        setLiveRun(detail)
        setRuns((current) => upsertRun(current, detail))
      } else {
        followRef.current = false
        runIdRef.current = detail.id
        setViewed(detail)
      }
      sync(selected, dirtyRef.current)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function older() {
    const last = runs[runs.length - 1]
    if (!selected || !last) return
    const page = await workflowRuns(await store.ready(), selected, 20, { startedAt: last.startedAt, id: last.id })
    setRuns((current) => [...current, ...page.runs])
    setHasMore(page.hasMore)
  }

  async function loadVersions() {
    if (!selected) return
    try {
      const { versions: next } = await workflowVersions(await store.ready(), selected)
      setVersions(next)
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function preview(version: WorkflowVersion) {
    if (!selected) return
    let snapshot
    try {
      ;({ graph: snapshot } = await workflowVersion(await store.ready(), selected, version.id))
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
      return
    }
    previewRef.current = version
    setPreviewId(version.id)
    setViewed(null)
    setVersionGraph(snapshot)
    setVersionLabelText(tr('Version {revision} · Saved {time}').replaceAll('{revision}', String(version.revision)).replaceAll('{time}', appFormat.dateTime(version.createdAt)))
  }

  function showCurrent() {
    previewRef.current = null
    setPreviewId(null)
    setVersionGraph(null)
    setVersionLabelText(null)
  }

  async function restore() {
    const version = previewRef.current
    if (!selected || !version) return
    const { workflow } = await restoreWorkflowVersion(await store.ready(), selected, version.id)
    adopt(workflow)
    setNotice(null)
  }

  async function step(nodeId: string) {
    if (!selected || await settle() !== 'ok') return
    const { step: result } = await runWorkflowStep(await store.ready(), selected, nodeId, crypto.randomUUID())
    setSolo((current) => [...current, result])
  }

  async function retry(stepId: string) {
    const run = historical ? viewed : liveRun
    try {
      const { step: result } = await retryWorkflowStep(await store.ready(), stepId)
      if (run?.steps.some((step) => step.id === stepId)) await adoptRun(run.id)
      else setSolo((current) => [...current, result])
    } catch (error) {
      if (!store.reportWorkflowFailure(error)) setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  async function decide(stepId: string, approved: boolean) {
    await decideWorkflowStep(await store.ready(), stepId, approved)
  }

  async function haltStep(stepId: string) {
    await stopWorkflowStep(await store.ready(), stepId)
    const id = viewed?.id ?? liveRun?.id
    if (id) await adoptRun(id)
  }

  async function stop() {
    const id = viewed?.id ?? liveRun?.id
    if (!id) return
    await stopWorkflowRun(await store.ready(), id)
    await adoptRun(id)
  }

  async function adoptRun(id: string) {
    const { run } = await fetchWorkflowRun(await store.ready(), id)
    setLiveRun((current) => (current?.id === id ? run : current))
    setViewed((current) => (current?.id === id ? run : current))
    setRuns((current) => upsertRun(current, run))
    const open = run.status === 'running' || run.status === 'approval' || run.status === 'stopping'
    if (!open) setSolo((current) => current.filter((step) => !run.steps.some((item) => item.nodeId === step.nodeId)))
  }

  async function refreshRuns() {
    if (!selected) return
    const page = await workflowRuns(await store.ready(), selected, 20)
    setRuns((current) => {
      const byId = new Map(page.runs.map((run) => [run.id, run]))
      for (const run of current) if (!byId.has(run.id)) byId.set(run.id, run)
      return [...byId.values()].sort((a, b) => b.number - a.number)
    })
    setHasMore(page.hasMore)
  }
}

function runTone(status: string): 'text' | 'added' | 'danger' | 'attention' | 'secondary' {
  if (status === 'done') return 'added'
  if (status === 'failed') return 'danger'
  if (status === 'approval') return 'attention'
  if (status === 'running' || status === 'stopping') return 'text'
  return 'secondary'
}

function upsertRun(current: RunSummary[], run: RunSummary): RunSummary[] {
  const next = current.filter((item) => item.id !== run.id)
  next.push({ id: run.id, number: run.number, source: run.source, status: run.status, startedAt: run.startedAt, endedAt: run.endedAt, error: run.error })
  return next.sort((a, b) => b.number - a.number)
}

function withTriggers(preview: Graph, saved: Graph): Graph {
  const nodes = preview.nodes.map((node) => {
    if (node.kind !== 'trigger') return node
    const trigger = saved.nodes.find((item) => item.id === node.id)
    return trigger ? { ...trigger, at: node.at } : node
  })
  return { ...preview, nodes }
}
