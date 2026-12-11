// Maps between the API's Flow message and Vue Flow's nodes/edges.
import { create } from '@bufbuild/protobuf'
import type { Edge, Node } from '@xyflow/vue'

import { type Flow, FlowEdgeSchema, FlowNodeSchema, type NodeSettings } from '@/gen/rustmation/v1/flow_pb'

import { type Config, ERROR, MAIN } from './schema'

// Type aliases (not interfaces) so they satisfy xyflow's Record<string, unknown>.
export type NodeData = {
  /** Node type id, e.g. "core.set". */
  type: string
  config: Config
  disabled: boolean
  settings?: NodeSettings
  name?: string
  pinData?: string
  runtimePorts?: string[]
}

export type EdgeData = {
  /** Items that passed along this edge in the displayed run. */
  items?: number
}

export const NODE_COMPONENT = 'rustmation'

export function parseConfig(json: string): Config {
  if (!json.trim()) return {}
  try {
    const value: unknown = JSON.parse(json)
    return value && typeof value === 'object' && !Array.isArray(value) ? (value as Config) : {}
  } catch {
    return {}
  }
}

export function port(p: string | null | undefined): string {
  return p || MAIN
}

export function graphEdge(
  from: string,
  fromPort: string | null | undefined,
  to: string,
  toPort: string | null | undefined,
): Edge<EdgeData> {
  const sourceHandle = port(fromPort)
  const targetHandle = port(toPort)
  return {
    id: `${from}:${sourceHandle}->${to}:${targetHandle}`,
    source: from,
    target: to,
    sourceHandle,
    targetHandle,
    data: {},
    type: 'smoothstep',
    pathOptions: { borderRadius: 16 },
    class: sourceHandle === ERROR ? 'error-edge' : undefined,
    // Vue Flow emits `tabIndex`, but the SVG edge needs lowercase `tabindex`.
    domAttributes: { tabindex: 0 },
  }
}

export function toGraph(flow: Pick<Flow, 'nodes' | 'edges'>): { nodes: Node<NodeData>[]; edges: Edge<EdgeData>[] } {
  return {
    nodes: flow.nodes.map((n) => ({
      id: n.id,
      type: NODE_COMPONENT,
      position: { x: n.x, y: n.y },
      data: {
        type: n.type, config: parseConfig(n.configJson), disabled: n.disabled, name: n.name, pinData: n.pinDataJson,
        ...(n.settings ? { settings: n.settings } : {}),
      },
    })),
    edges: flow.edges.map((e) => graphEdge(e.from, e.fromPort, e.to, e.toPort)),
  }
}

export function fromGraph(nodes: Node<NodeData>[], edges: Edge<EdgeData>[]) {
  const wire = (p: string | null | undefined) => (port(p) === MAIN ? '' : port(p))
  return {
    nodes: nodes.map((n) =>
      create(FlowNodeSchema, {
        id: n.id,
        type: n.data?.type ?? '',
        configJson: n.data && Object.keys(n.data.config).length ? JSON.stringify(n.data.config) : '',
        settings: n.data?.settings,
        name: n.data?.name,
        pinDataJson: n.data?.pinData,
        disabled: n.data?.disabled,
        x: Math.round(n.position.x),
        y: Math.round(n.position.y),
      }),
    ),
    edges: edges.map((e) =>
      create(FlowEdgeSchema, {
        from: e.source,
        to: e.target,
        fromPort: wire(e.sourceHandle),
        toPort: wire(e.targetHandle),
      }),
    ),
  }
}

/** A node id like `http1` that is not taken yet. */
export function nextNodeId(type: string, taken: Iterable<string>): string {
  const base = (type.split('@')[0]?.split('.').pop() ?? 'node').replace(/[^a-z0-9]/gi, '') || 'node'
  const used = new Set(taken)
  let i = 1
  while (used.has(`${base}${i}`)) i++
  return `${base}${i}`
}
