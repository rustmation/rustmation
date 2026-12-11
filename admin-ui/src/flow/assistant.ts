import { equals } from '@bufbuild/protobuf'
import type { InjectionKey } from 'vue'

import type { AssistantPurpose } from '@/gen/rustmation/v1/assistant_pb'
import { type Flow, FlowNodeSchema } from '@/gen/rustmation/v1/flow_pb'

export type AssistantEntry = {
  purpose: AssistantPurpose
  prompt?: string
  nodeId?: string
  useExpression?: (value: string) => void
}

export const editorAssistant: InjectionKey<(entry: AssistantEntry) => void> = Symbol('editor assistant')

export function draftChanges(base: Flow, preview: Flow) {
  const before = new Map(base.nodes.map((node) => [node.id, node]))
  const after = new Map(preview.nodes.map((node) => [node.id, node]))
  const edgeKey = (edge: Flow['edges'][number]) => JSON.stringify([edge.from, edge.fromPort, edge.to, edge.toPort])
  const oldEdges = new Set(base.edges.map(edgeKey))
  const newEdges = new Set(preview.edges.map(edgeKey))
  return {
    added: preview.nodes.filter((node) => !before.has(node.id)),
    removed: base.nodes.filter((node) => !after.has(node.id)),
    changed: preview.nodes.filter((node) => {
      const current = before.get(node.id)
      return current && (!equals(FlowNodeSchema, { ...current, configJson: '' }, { ...node, configJson: '' })
        || canonicalConfig(current.configJson) !== canonicalConfig(node.configJson))
    }),
    addedConnections: [...newEdges].filter((edge) => !oldEdges.has(edge)).length,
    removedConnections: [...oldEdges].filter((edge) => !newEdges.has(edge)).length,
  }
}

function canonicalConfig(text: string) {
  try {
    const value: unknown = JSON.parse(text || '{}')
    return JSON.stringify(value, (_, member: unknown): unknown => {
      if (typeof member === 'object' && member && !Array.isArray(member)) {
        return Object.fromEntries(Object.entries(member).sort(([a], [b]) => a.localeCompare(b)))
      }
      return member
    })
  } catch {
    return text
  }
}
