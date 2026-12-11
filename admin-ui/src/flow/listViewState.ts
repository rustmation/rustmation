import type { LocationQuery, LocationQueryRaw } from 'vue-router'

import { FlowActivityFilter, FlowVersionView, SubflowRole, type FlowListState } from '@/gen/rustmation/v1/flow_pb'

const stateKeys = ['view', 'version', 'q', 'folder', 'subfolders', 'status', 'role', 'tag', 'untagged', 'activity', 'days', 'mode']

export function hasFlowListQuery(query: LocationQuery): boolean {
  return stateKeys.some((key) => Object.hasOwn(query, key))
}

export function flowListQuery(state: FlowListState, mayReadExecutions: boolean): LocationQueryRaw {
  const filters = state.filters
  let activity: string | undefined
  if (mayReadExecutions && filters) {
    if (filters.activity === FlowActivityFilter.NEVER) activity = 'never'
    else if (filters.activity === FlowActivityFilter.IDLE) activity = 'idle'
    else if (filters.includeActivity) activity = 'all'
  }
  return {
    view: state.flat ? 'flat' : undefined,
    version: filters?.version === FlowVersionView.PUBLISHED ? 'published' : undefined,
    q: filters?.search || undefined,
    folder: filters?.unfiled ? 'unfiled' : filters?.folderId || undefined,
    subfolders: filters?.folderId && !filters.includeSubfolders ? 'no' : undefined,
    status: filters?.active === undefined ? undefined : filters.active ? 'active' : 'inactive',
    role: filters?.subflowRole === SubflowRole.CALLER ? 'caller' : filters?.subflowRole === SubflowRole.CALLABLE ? 'callable' : undefined,
    tag: filters?.tags.length ? [...filters.tags].sort() : undefined,
    untagged: filters?.untagged ? 'yes' : undefined,
    activity,
    days: activity === 'idle' && (filters?.idleDays === 30 || filters?.idleDays === 180) ? String(filters.idleDays) : undefined,
    mode: activity && filters?.productionOnly ? 'production' : undefined,
  }
}
