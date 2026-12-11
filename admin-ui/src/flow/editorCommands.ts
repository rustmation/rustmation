import { clone, create } from '@bufbuild/protobuf'

import { type Flow, FlowEdgeSchema, FlowNodeSchema } from '@/gen/rustmation/v1/flow_pb'
import { nextNodeId } from './convert'

/** Undo snapshots are small, isolated drafts; redo is dropped on a new edit. */
export class EditorHistory {
  private entries: string[] = []
  private cursor = -1

  get canUndo() { return this.cursor > 0 }
  get canRedo() { return this.cursor + 1 < this.entries.length }

  record(snapshot: string) {
    if (this.entries[this.cursor] === snapshot) return
    this.entries = [...this.entries.slice(0, this.cursor + 1), snapshot].slice(-50)
    this.cursor = this.entries.length - 1
  }

  undo() {
    if (this.canUndo) return this.entries[--this.cursor]
  }

  redo() {
    if (this.canRedo) return this.entries[++this.cursor]
  }
}

export function copyGraph(graph: Flow, selected: Set<string>) {
  return {
    nodes: graph.nodes.filter((node) => selected.has(node.id)),
    edges: graph.edges.filter((edge) => selected.has(edge.from) && selected.has(edge.to)),
  }
}

export function preservesTrigger(triggerIds: readonly string[], deletedIds: readonly string[]) {
  const deleted = new Set(deletedIds)
  return triggerIds.length === 0 || triggerIds.some((id) => !deleted.has(id))
}

export function duplicateGraph(graph: Pick<Flow, 'nodes' | 'edges'>, taken: Iterable<string>) {
  const used = new Set(taken)
  const ids = new Map<string, string>()
  for (const node of graph.nodes) {
    if (ids.has(node.id) || !node.id || !node.type) throw new Error('Invalid clipboard node')
    const id = nextNodeId(node.type, used)
    used.add(id)
    ids.set(node.id, id)
  }
  const nodes = graph.nodes.map((node) => {
    const copy = clone(FlowNodeSchema, node)
    copy.id = ids.get(node.id) ?? node.id
    copy.x += 36
    copy.y += 36
    // Rewrite literal node references inside copied config only when the target is also copied.
    if (copy.configJson) {
      const config: unknown = JSON.parse(copy.configJson)
      copy.configJson = JSON.stringify(config, (_, value: unknown) =>
        typeof value === 'string'
          ? value.replace(/\$\(([\"'])([\w-]+)\1\)/g, (original: string, _: string, old: string) =>
            ids.has(old) ? `$('${ids.get(old)}')` : original,
          )
          : value,
      )
    }
    return copy
  })
  const edges = graph.edges.flatMap((edge) => {
    const from = ids.get(edge.from)
    const to = ids.get(edge.to)
    return from && to ? [create(FlowEdgeSchema, { ...edge, from, to })] : []
  })
  return { nodes, edges }
}

export function layoutGraph(graph: Pick<Flow, 'nodes' | 'edges'>) {
  const degree = new Map(graph.nodes.map((node) => [node.id, 0]))
  const children = new Map<string, string[]>()
  const depth = new Map<string, number>()
  for (const edge of graph.edges) {
    degree.set(edge.to, (degree.get(edge.to) ?? 0) + 1)
    const siblings = children.get(edge.from) ?? []
    siblings.push(edge.to)
    children.set(edge.from, siblings)
  }
  const ready = graph.nodes.filter((node) => degree.get(node.id) === 0).map((node) => node.id)
  for (const id of ready) {
    for (const child of children.get(id) ?? []) {
      depth.set(child, Math.max(depth.get(child) ?? 0, (depth.get(id) ?? 0) + 1))
      const count = (degree.get(child) ?? 1) - 1
      degree.set(child, count)
      if (count === 0) ready.push(child)
    }
  }
  const nextRow = new Map<number, number>()
  return graph.nodes.map((node) => {
    if (node.type === 'core.note') return node
    const column = depth.get(node.id) ?? 0
    const row = nextRow.get(column) ?? 0
    nextRow.set(column, row + 1)
    return create(FlowNodeSchema, { ...node, x: 60 + column * 310, y: 80 + row * 150 })
  })
}
