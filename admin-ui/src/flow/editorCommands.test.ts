import { create, fromJsonString, toJsonString } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { FlowSchema } from '@/gen/rustmation/v1/flow_pb'

import { dataFields } from './dataMapping'
import { copyGraph, duplicateGraph, EditorHistory, layoutGraph, preservesTrigger } from './editorCommands'

describe('editor commands', () => {
  it('discards redo after a new edit and does not record duplicate states', () => {
    const history = new EditorHistory()
    history.record('start')
    history.record('edited')
    history.record('edited')
    expect(history.undo()).toBe('start')
    expect(history.redo()).toBe('edited')
    expect(history.undo()).toBe('start')
    history.record('different')
    expect(history.redo()).toBeUndefined()
    expect(history.undo()).toBe('start')
  })

  it('preserves selected connections, references, pins, and disabled nodes through the clipboard', () => {
    const graph = create(FlowSchema, {
      nodes: [
        { id: 'start', type: 'trigger.start', pinDataJson: '{"main":[{"id":1}]}' },
        { id: 'target', type: 'core.set', configJson: `{"test":"{{ $('start').id }}"}`, disabled: true },
        { id: 'other', type: 'core.noop' },
      ],
      edges: [{ from: 'start', to: 'target' }, { from: 'start', to: 'other' }],
    })
    const selection = copyGraph(graph, new Set(['start', 'target']))
    const clipboard = toJsonString(FlowSchema, create(FlowSchema, selection))
    const copy = duplicateGraph(fromJsonString(FlowSchema, clipboard), graph.nodes.map((node) => node.id))
    const [start, target] = copy.nodes
    expect(start?.id).not.toBe('start')
    expect(start?.pinDataJson).toBe(graph.nodes[0]?.pinDataJson)
    expect(target?.configJson).toContain(`$('${start?.id}')`)
    expect(target?.disabled).toBe(true)
    expect(copy.edges).toMatchObject([{ from: start?.id, to: target?.id }])
    const laidOut = layoutGraph(graph)
    expect(laidOut.find((node) => node.id === 'target')?.x).toBeGreaterThan(laidOut[0]?.x ?? 0)
  })

  it('only blocks a deletion batch when it would remove every existing trigger', () => {
    expect(preservesTrigger(['start'], ['start'])).toBe(false)
    expect(preservesTrigger(['start', 'cron'], ['start', 'cron', 'step'])).toBe(false)
    expect(preservesTrigger(['start', 'cron'], ['cron', 'step'])).toBe(true)
    expect(preservesTrigger(['start'], [])).toBe(true)
    expect(preservesTrigger([], ['step'])).toBe(true)
  })

  it('uses bracket paths for non-identifier fields and array indices', () => {
    expect(dataFields([{ 'order details': [{ total: 3 }] }]).map(({ path }) => path)).toEqual([
      '$json["order details"]', '$json["order details"][0]', '$json["order details"][0].total',
    ])
  })
})
