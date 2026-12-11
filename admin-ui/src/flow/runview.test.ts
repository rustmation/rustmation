import { create } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { RunStateSchema } from '@/gen/rustmation/v1/run_pb'

import { edgeItems, isActive, nodeStates, totalItems } from './runview'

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
})
