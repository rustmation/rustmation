// Pure helpers that turn a run state (statuses and item counts, never item
// data) into what the canvas shows.
import type { NodeRunState, RunState } from '@/gen/rustmation/v1/run_pb'

import { port } from './convert'

export type NodeStatus = 'running' | 'waiting' | 'succeeded' | 'failed' | 'skipped' | 'cancelled'

export const ACTIVE_RUN = ['queued', 'running', 'waiting']

export function isActive(state: RunState | undefined): boolean {
  return !!state?.run && ACTIVE_RUN.includes(state.run.status)
}

export function nodeStates(state: RunState | undefined): Map<string, NodeRunState> {
  return new Map((state?.nodes ?? []).map((n) => [n.nodeId, n]))
}

/** Items that travelled along an edge, when the source has output counts. */
export function edgeItems(
  states: Map<string, NodeRunState>,
  edge: { source: string; sourceHandle?: string | null },
): number | undefined {
  const s = states.get(edge.source)
  const count = s?.itemCounts[port(edge.sourceHandle)]
  if (s?.status === 'succeeded') return Number(count ?? 0n)
  return s?.status === 'skipped' && count !== undefined ? Number(count) : undefined
}

/** Total items a node emitted on all ports. */
export function totalItems(s: NodeRunState | undefined): number {
  return s ? Object.values(s.itemCounts).reduce((sum, n) => sum + Number(n), 0) : 0
}

export function formatTime(rfc3339: string): string {
  if (!rfc3339) return ''
  return new Date(rfc3339).toLocaleString()
}

export function duration(from: string, to: string): string {
  if (!from || !to) return ''
  const ms = new Date(to).getTime() - new Date(from).getTime()
  return ms < 1000 ? `${ms} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms / 60_000)} min`
}
