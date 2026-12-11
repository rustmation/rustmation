import { create } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { NodeTypeSchema } from '@/gen/rustmation/v1/flow_pb'

import { NODE_WIDTH, inputPortFree, overlaps, placeAtPoint, quickAddConnection } from './quickAdd'

const set = create(NodeTypeSchema, { type: 'core.set', inputs: ['main'], outputs: ['main'] })
const merge = create(NodeTypeSchema, { type: 'core.merge', inputs: ['input1', 'input2'], outputs: ['main'] })
const webhook = create(NodeTypeSchema, { type: 'trigger.webhook', trigger: true, inputs: [], outputs: ['main'] })

describe('quick add', () => {
  it('connects the dragged output to the first input of the new node', () => {
    expect(quickAddConnection(merge, {}, 'merge1', { nodeId: 'if1', port: 'false', side: 'source' }))
      .toEqual({ source: 'if1', sourceHandle: 'false', target: 'merge1', targetHandle: 'input1' })
    expect(quickAddConnection(webhook, {}, 'hook1', { nodeId: 'a', port: 'main', side: 'source' })).toBeUndefined()
  })

  it('connects the first output of the new node to a dragged input', () => {
    expect(quickAddConnection(set, {}, 'set1', { nodeId: 'merge1', port: 'input2', side: 'target' }))
      .toEqual({ source: 'set1', sourceHandle: 'main', target: 'merge1', targetHandle: 'input2' })
  })

  it('places the connecting handle on the drop point', () => {
    // One input in an 88 px tile: the handle sits halfway down.
    expect(placeAtPoint(set, {}, { x: 300, y: 200 }, 'source')).toEqual({ x: 300, y: 156 })
    expect(placeAtPoint(set, {}, { x: 300, y: 200 }, 'target')).toEqual({ x: 300 - NODE_WIDTH, y: 156 })
    // Merge: the first of two inputs sits a third of the way down.
    expect(placeAtPoint(merge, {}, { x: 0, y: 72 }, 'source')).toEqual({ x: 0, y: 72 - 88 / 3 })
    expect(placeAtPoint(set, {}, { x: 100, y: 100 })).toEqual({ x: 100 - NODE_WIDTH / 2, y: 56 })
  })

  it('rejects an occupied named input but allows more edges into main', () => {
    const edges = [{ target: 'merge1', targetHandle: 'input2' }, { target: 'set1', targetHandle: 'main' }]
    expect(inputPortFree(edges, 'merge1', 'input2')).toBe(false)
    expect(inputPortFree(edges, 'merge1', 'input1')).toBe(true)
    expect(inputPortFree(edges, 'set1', 'main')).toBe(true)
  })

  it('detects overlap with an existing node', () => {
    expect(overlaps({ x: 50, y: 30 }, [{ position: { x: 0, y: 0 } }])).toBe(true)
    expect(overlaps({ x: 280, y: 0 }, [{ position: { x: 0, y: 0 } }])).toBe(false)
  })
})
