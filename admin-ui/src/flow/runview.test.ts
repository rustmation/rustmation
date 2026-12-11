import { create } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { FlowNodeSchema } from '@/gen/rustmation/v1/flow_pb'
import { RunStateSchema } from '@/gen/rustmation/v1/run_pb'

import { debugEntries, debugLogNames, edgeItems, failedNode, isActive, nodeStates, totalItems } from './runview'

const state = create(RunStateSchema, {
  run: { status: 'running' },
  nodes: [
    { nodeId: 'if', status: 'succeeded', itemCounts: { true: 3n, false: 0n } },
    { nodeId: 'http', status: 'running' },
    { nodeId: 'bypass', status: 'skipped', itemCounts: { main: 3n } },
    { nodeId: 'unreached', status: 'skipped' },
  ],
})

describe('run view', () => {
  it('counts items per edge from the source port', () => {
    const states = nodeStates(state)
    expect(edgeItems(states, { source: 'if', sourceHandle: 'true' })).toBe(3)
    expect(edgeItems(states, { source: 'if', sourceHandle: 'false' })).toBe(0)
    expect(edgeItems(states, { source: 'http', sourceHandle: 'main' })).toBeUndefined()
    expect(edgeItems(states, { source: 'bypass' })).toBe(3)
    expect(edgeItems(states, { source: 'bypass', sourceHandle: 'error' })).toBeUndefined()
    expect(edgeItems(states, { source: 'unreached' })).toBeUndefined()
    expect(totalItems(states.get('if'))).toBe(3)
  })

  it('knows when a run is active', () => {
    expect(isActive(state)).toBe(true)
    expect(isActive(create(RunStateSchema, { run: { status: 'failed' } }))).toBe(false)
  })

  it('only attributes a terminal execution failure to a single failed node', () => {
    const failed = { nodeId: 'http', status: 'failed', error: 'Request failed' }
    const retrying = { nodeId: 'poll', status: 'waiting', error: 'Attempt failed' }
    const handled = { nodeId: 'map', status: 'succeeded', errorCount: 1 }
    expect(failedNode(create(RunStateSchema, {
      run: { status: 'failed' },
      nodes: [handled, failed, retrying],
    }))?.nodeId).toBe('http')
    expect(failedNode(create(RunStateSchema, {
      run: { status: 'failed' },
      nodes: [retrying, handled],
    }))).toBeUndefined()
    expect(failedNode(create(RunStateSchema, {
      run: { status: 'failed' },
      nodes: [failed, { ...failed, nodeId: 'write' }],
    }))).toBeUndefined()
    expect(failedNode(create(RunStateSchema, {
      run: { status: 'running' },
      nodes: [failed],
    }))).toBeUndefined()
  })

  it('shows completed Log nodes newest first without skipped or substituted output', () => {
    const first = '2026-12-10T12:00:00Z'
    const later = '2026-12-10T12:00:01Z'
    const nodes = [
      create(FlowNodeSchema, { id: 'log1', type: 'core.log', name: 'After filter' }),
      create(FlowNodeSchema, { id: 'log2', type: 'core.log' }),
      create(FlowNodeSchema, { id: 'log3', type: 'core.log' }),
      create(FlowNodeSchema, { id: 'log4', type: 'core.log', pinDataJson: '{"main":[{}]}' }),
      create(FlowNodeSchema, { id: 'log5', type: 'core.log' }),
      create(FlowNodeSchema, { id: 'set', type: 'core.set' }),
    ]
    const states = nodeStates(create(RunStateSchema, {
      nodes: [
        { nodeId: 'log1', status: 'succeeded', finishedAt: first, itemCounts: { main: 2n } },
        { nodeId: 'log2', status: 'succeeded', finishedAt: later },
        { nodeId: 'log3', status: 'skipped', finishedAt: later, itemCounts: { main: 3n } },
        { nodeId: 'log4', status: 'succeeded', finishedAt: later, itemCounts: { main: 1n } },
        { nodeId: 'log5', status: 'running' },
        { nodeId: 'set', status: 'succeeded', finishedAt: later, itemCounts: { main: 3n } },
      ],
    }))
    const result = debugEntries(states, debugLogNames(nodes))
    expect(result).toEqual([
      { nodeId: 'log2', name: 'Log', finishedAt: later, count: 0 },
      { nodeId: 'log1', name: 'After filter', finishedAt: first, count: 2 },
    ])
    expect(debugEntries(states, debugLogNames(nodes, 'log1'))).toEqual([result[1]])
  })
})
