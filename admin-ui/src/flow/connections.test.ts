import { create } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { NodeTypeSchema } from '@/gen/wormation/v1/flow_pb'

import { connectionAvailable, insertionPorts, splitEdge } from './connections'
import { fromGraph, graphEdge } from './convert'
import { inputPorts } from './schema'

const set = create(NodeTypeSchema, { type: 'core.set', inputs: ['main'], outputs: ['main'] })
const merge = create(NodeTypeSchema, { type: 'core.merge', inputs: ['input1', 'input2'], outputs: ['main'] })
const newSetPorts = { input: 'main', output: 'main' }

describe('connection insertion', () => {
  it('replaces a main connection in place and leaves other edges unchanged', () => {
    const edge = graphEdge('a', 'main', 'b', 'main')
    const other = graphEdge('a', 'main', 'c', 'main')
    const result = splitEdge([edge, other], edge, 'set1', newSetPorts, ['main'], set)
    expect(result).toEqual([
      graphEdge('a', 'main', 'set1', 'main'),
      graphEdge('set1', 'main', 'b', 'main'),
      other,
    ])
    expect(result?.[2]).toBe(other)
  })

  it.each(['false', 'error'])('preserves %s and the occupied Merge input through save', (output) => {
    const edge = graphEdge('if1', output, 'merge1', 'input2')
    const other = graphEdge('if1', 'true', 'merge1', 'input1')
    const result = splitEdge([other, edge], edge, 'set1', newSetPorts, ['true', 'false', 'error'], merge)
    expect(result?.[1]?.class).toBe(output === 'error' ? 'error-edge' : undefined)
    expect(fromGraph([], result ?? []).edges).toMatchObject([
      { from: 'if1', fromPort: 'true', to: 'merge1', toPort: 'input1' },
      { from: 'if1', fromPort: output, to: 'set1', toPort: '' },
      { from: 'set1', fromPort: '', to: 'merge1', toPort: 'input2' },
    ])
  })

  it('rejects a stale edge, missing ports and a conflicting named input', () => {
    const edge = graphEdge('if1', 'false', 'merge1', 'input2')
    const other = graphEdge('if1', 'true', 'merge1', 'input2')
    expect(splitEdge([other], edge, 'set1', newSetPorts, ['false'], merge)).toBeUndefined()
    expect(splitEdge([edge], edge, 'set1', newSetPorts, ['true'], merge)).toBeUndefined()
    expect(splitEdge([edge], edge, 'set1', newSetPorts, ['false'], set)).toBeUndefined()
    expect(splitEdge([edge, other], edge, 'set1', newSetPorts, ['true', 'false'], merge)).toBeUndefined()
    expect(connectionAvailable(edge, [edge])).toBe(true)
  })

  it('uses the configured Merge ports for connections and insertion', () => {
    const config = { mode: 'chooseBranch', inputCount: '3', branch: '3' }
    const edge = graphEdge('if1', 'true', 'merge1', 'input3')
    expect(inputPorts(merge, config)).toEqual(['input1', 'input2', 'input3'])
    expect(inputPorts(merge, { mode: 'combineByPosition', inputCount: 3 })).toEqual(['input1', 'input2'])
    expect(inputPorts(merge, { mode: 'combineByPosition', combineInputCount: '4' })).toEqual(['input1', 'input2', 'input3', 'input4'])
    expect(inputPorts(merge, { mode: 'combineByField', combineInputCount: 5 })).toEqual(['input1', 'input2'])
    expect(inputPorts(merge, { inputCount: 17 })).toEqual(['input1', 'input2'])
    expect(splitEdge([edge], edge, 'set1', newSetPorts, ['true'], merge)).toBeUndefined()
    expect(splitEdge([edge], edge, 'set1', newSetPorts, ['true'], merge, config)).toEqual([
      graphEdge('if1', 'true', 'set1', 'main'),
      graphEdge('set1', 'main', 'merge1', 'input3'),
    ])
  })

  it('prefers main and skips error outputs, using inspected ports when provided', () => {
    const plugin = create(NodeTypeSchema, { inputs: ['input1', 'input2'], outputs: ['error', 'fallback', 'main'] })
    expect(insertionPorts(plugin, {})).toEqual({ input: 'input1', output: 'main' })
    expect(insertionPorts(plugin, {}, ['error', 'fallback'])).toEqual({ input: 'input1', output: 'fallback' })
    expect(insertionPorts(plugin, {}, ['error'])).toBeUndefined()
    expect(insertionPorts(plugin, {}, [])).toBeUndefined()
  })
})
