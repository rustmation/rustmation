// Node metadata helpers: config form schema, ports and labels.
import { type NodeType, OnError } from '@/gen/rustmation/v1/flow_pb'

export const MAIN = 'main'
export const ERROR = 'error'

/** dataTransfer type used when dragging a node type from the palette. */
export const DRAG_TYPE = 'application/x-rustmation-node'

export type FieldType =
  | 'string'
  | 'text'
  | 'code'
  | 'number'
  | 'boolean'
  | 'select'
  | 'keyValue'
  | 'conditions'
  | 'assignments'
  | 'rules'
  | 'credential'
  | 'subflow'
  | 'subflowMapping'
  | 'aiModel'

export type Field = {
  name: string
  label: string
  type: FieldType
  default?: unknown
  placeholder?: string
  expression?: boolean
  options?: { value: string; label: string }[]
  /** Show only while another field has one of these values. */
  showIf?: Record<string, string[]>
}

export type Config = Record<string, unknown>

export function fields(type: NodeType | undefined): Field[] {
  if (!type?.configSchemaJson) return []
  try {
    return (JSON.parse(type.configSchemaJson) as { fields?: Field[] }).fields ?? []
  } catch {
    return []
  }
}

export function isVisible(field: Field, config: Config, all: Field[]): boolean {
  if (!field.showIf) return true
  return Object.entries(field.showIf).every(([other, values]) => {
    const def = all.find((f) => f.name === other)?.default
    return values.includes(String(config[other] ?? def ?? ''))
  })
}

/** Defaults for a newly placed node. */
export function defaultConfig(type: NodeType | undefined): Config {
  const config: Config = {}
  for (const f of fields(type)) {
    if (f.default !== undefined) config[f.name] = f.default
  }
  return config
}

type RoutingConfig = { rules?: { name?: string }[]; categories?: { name?: string }[]; fallback?: boolean }

/** Output ports for a node; mirrors the server's `Node::output_ports`. */
export function hasRuntimePorts(type: NodeType | undefined) {
  return type?.dynamicOutputs && type.type !== 'ai.classify' && type.type !== 'core.switch'
}

export function outputPorts(type: NodeType | undefined, config: Config, onError?: OnError, runtimePorts?: string[]): string[] {
  let ports = runtimePorts ?? type?.outputs ?? [MAIN]
  if (type?.dynamicOutputs && !hasRuntimePorts(type)) {
    const cfg = config as RoutingConfig
    if (type?.type === 'ai.classify') {
      ports = [...(cfg.categories ?? []).map((_, i) => String(i)), 'other']
    } else {
      ports = (cfg.rules ?? []).map((_, i) => String(i))
      if (cfg.fallback) ports.push('fallback')
    }
  }
  const extra = onError === OnError.ERROR_OUTPUT ? ERROR : onError === OnError.CONTINUE ? MAIN : undefined
  return extra && !ports.includes(extra) ? [...ports, extra] : ports
}

export function inputPorts(type: NodeType | undefined): string[] {
  return type ? type.inputs : [MAIN]
}

export function bypassPort(type: NodeType | undefined, config: Config, runtimePorts?: string[]) {
  if (!type || type.trigger || !type.inputs.length || (hasRuntimePorts(type) && !runtimePorts)) return undefined
  const declared = outputPorts(type, config, undefined, runtimePorts)
  return declared.includes(MAIN) ? MAIN : declared.find((port) => port !== ERROR)
}

export function portLabel(port: string, config: Config): string {
  if (port === MAIN) return ''
  if (/^\d+$/.test(port)) {
    const cfg = config as RoutingConfig
    const rule = (cfg.rules ?? cfg.categories)?.[Number(port)]
    return rule?.name || `Rule ${Number(port) + 1}`
  }
  if (port === 'fallback') return 'Fallback'
  if (port === ERROR) return 'Error'
  const input = /^input(\d+)$/.exec(port)
  return input ? `Input ${input[1]}` : port
}
