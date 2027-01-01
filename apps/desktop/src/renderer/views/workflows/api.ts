// Host workflow methods. The host owns the graph; these are the intents.

import type { HostClient } from '../../client/host-client'
import type { Graph, RunDetail, RunSummary, WorkflowDetail, WorkflowStep, WorkflowSummary, WorkflowVersion } from './workflow.ts'

export const listWorkflows = (client: HostClient) => client.call<{ workflows: WorkflowSummary[] }>('workflows', { includeNative: true })

export const fetchWorkflow = (client: HostClient, id: string, reveal = false) =>
  client.call<{ workflow: WorkflowDetail }>('workflow', { id, reveal })

export const createWorkflow = (client: HostClient, title: string, graph?: Graph, script?: string) =>
  client.call<{ workflow: WorkflowDetail }>('createWorkflow', { title, ...(graph ? { graph } : {}), ...(script ? { script } : {}) })

export const renameWorkflow = (client: HostClient, id: string, title: string) =>
  client.call<{ workflow: WorkflowSummary }>('renameWorkflow', { id, title })

export const deleteWorkflow = (client: HostClient, id: string) => client.call('deleteWorkflow', { id })

export const setWorkflowEnabled = (client: HostClient, id: string, enabled: boolean) =>
  client.call<{ workflow: WorkflowSummary }>('setWorkflowEnabled', { id, enabled })

export const saveWorkflowGraph = (client: HostClient, id: string, baseRevision: number, graph: Graph) =>
  client.call<{ ok: true; revision: number; workflow: WorkflowDetail } | { ok: false; conflict: true; workflow: WorkflowDetail }>('saveWorkflowGraph', { id, baseRevision, graph })

export const saveWorkflowScript = (client: HostClient, id: string, baseRevision: number, script: string) =>
  client.call<{ ok: true; revision: number; workflow: WorkflowDetail } | { ok: false; conflict: true; workflow: WorkflowDetail }>('saveWorkflowScript', { id, baseRevision, script })

export const workflowVersions = (client: HostClient, id: string) => client.call<{ versions: WorkflowVersion[] }>('workflowVersions', { id })

export const workflowVersion = (client: HostClient, id: string, versionId: string) =>
  client.call<{ graph: Graph }>('workflowVersion', { id, versionId })

export const restoreWorkflowVersion = (client: HostClient, id: string, versionId: string) =>
  client.call<{ workflow: WorkflowDetail }>('restoreWorkflowVersion', { id, versionId })

export const startWorkflowRun = (client: HostClient, id: string, requestId: string, fromNodeId?: string) =>
  client.call<{ run: RunDetail }>('startWorkflowRun', fromNodeId ? { id, requestId, fromNodeId } : { id, requestId })

export const stopWorkflowRun = (client: HostClient, runId: string) => client.call('stopWorkflowRun', { runId })

export const runWorkflowStep = (client: HostClient, id: string, nodeId: string, requestId: string) =>
  client.call<{ step: WorkflowStep }>('runWorkflowStep', { id, nodeId, requestId })

export const fetchWorkflowStep = (client: HostClient, stepId: string) => client.call<{ step: WorkflowStep }>('workflowStep', { stepId })

export const stopWorkflowStep = (client: HostClient, stepId: string) => client.call('stopWorkflowStep', { stepId })

export const retryWorkflowStep = (client: HostClient, stepId: string) => client.call<{ step: WorkflowStep }>('retryWorkflowStep', { stepId })

export const decideWorkflowStep = (client: HostClient, stepId: string, approved: boolean) =>
  client.call('decideWorkflowStep', { stepId, approved })

export const workflowRuns = (client: HostClient, id: string, limit: number, before?: { startedAt: number; id: string }) =>
  client.call<{ runs: RunSummary[]; hasMore: boolean }>('workflowRuns', before ? { id, limit, before } : { id, limit })

export const fetchWorkflowRun = (client: HostClient, runId: string) => client.call<{ run: RunDetail }>('workflowRun', { runId })

export const rotateWorkflowWebhook = (client: HostClient, id: string, nodeId: string) =>
  client.call<{ secret: string }>('rotateWorkflowWebhook', { id, nodeId })

export const workflowProjects = (client: HostClient) => client.call<{ projects: string[] }>('workflowProjects')

export const moveWorkflowFile = (client: HostClient, id: string, baseRevision: number, project: string | null) =>
  client.call('moveWorkflowFile', { id, baseRevision, project })

export const workflowActivity = (client: HostClient, stepId: string, before?: number, opened = false) =>
  client.call<{ text: string; before: number | null }>('workflowStepEntries', { stepId, before, opened })

export type ReviewChoice = { id: string; baseRevision: number; starter: string; overrides: { workflow?: { id: string }; steps: Record<string, { id: string }> } }
export type Reviewed = {
  file: string; branch: string; script: string; digest: string; children: string[]
  steps: { label?: string; bot?: string; chain: { harness: string; model?: string }[] }[]
}
export const previewWorkflowRun = (client: HostClient, body: ReviewChoice) =>
  client.call<Reviewed>('previewWorkflowRun', body)
export const startReviewedWorkflowRun = (client: HostClient, body: ReviewChoice, digest: string, args: unknown, remember: boolean) =>
  client.call<{ run: RunDetail }>('startReviewedWorkflowRun', { ...body, digest, args, remember, requestId: crypto.randomUUID() })

export type WorkflowModels = Record<string, { id: string; model?: string | null; effort?: string | null }>
export const workflowDefaults = async (client: HostClient) => {
  const [{ modelNames }, { stepsAtOnce }] = await Promise.all([
    client.call<{ modelNames: WorkflowModels }>('workflowModelNames', {}),
    client.call<{ stepsAtOnce: number }>('workflowSettings', {}),
  ])
  return { modelNames, stepsAtOnce }
}
export const saveWorkflowDefaults = async (client: HostClient, modelNames: WorkflowModels, stepsAtOnce: number) => {
  await client.call('setWorkflowModelNames', { modelNames })
  await client.call('setWorkflowStepsAtOnce', { stepsAtOnce })
}

export type WorkflowFile = { path?: string; root: string; file: string; workflowId?: string | null }
export type FilePreview = { script: string; digest: string; revision?: number; graph?: Graph; changed?: boolean }
export const projectFiles = async (client: HostClient) => {
  const { reviewFiles, unavailable } = await client.call<{ reviewFiles?: WorkflowFile[]; unavailable: string[] }>('workflowProjectFiles', {})
  if (!reviewFiles) throw new Error('Update Codync on that computer.')
  return { reviewFiles, unavailable }
}
export const previewFile = (client: HostClient, source: WorkflowFile) =>
  source.workflowId
    ? client.call<FilePreview>('previewWorkflowFile', { id: source.workflowId })
    : client.call<FilePreview>('previewProjectWorkflow', { root: source.root, file: source.file })
export const approveFile = async (client: HostClient, source: WorkflowFile, preview: FilePreview) => {
  if (source.workflowId) {
    await client.call('approveWorkflowFile', { id: source.workflowId, digest: preview.digest, baseRevision: preview.revision })
    return source.workflowId
  }
  return (await client.call<{ id: string }>('approveProjectWorkflow', { root: source.root, file: source.file, digest: preview.digest })).id
}
