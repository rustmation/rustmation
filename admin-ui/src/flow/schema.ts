// Node metadata helpers: config form schema, ports and labels.
import { type NodeSettings, type NodeType, OnError } from '@/gen/rustmation/v1/flow_pb'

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
  | 'fakerFields'
  | 'rules'
  | 'credential'
  | 'subflow'
  | 'subflowMapping'
  | 'aiModel'
  | 'hidden'
  | 'databaseTarget'
  | 'databaseSelect'

export type Field = {
  name: string
  label: string
  type: FieldType
  default?: unknown
  initial?: unknown
  namespaceLabel?: string
  placeholder?: string
  expression?: boolean
  options?: { value: string; label: string }[]
  generators?: FakerGenerator[]
  maxFields?: number
  /** Show only while another field has one of these values. */
  showIf?: Record<string, string[]>
}

export type FakerParameter = { name: string; label: string } & (
  | { type: 'number'; default: number }
  | { type: 'string'; default: string }
  | { type: 'choices'; required: true }
)

export type FakerGenerator = {
  value: string
  label: string
  category: string
  parameters: FakerParameter[]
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
  if (field.type === 'hidden') return false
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
    const value = f.initial ?? f.default
    if (value !== undefined) config[f.name] = value
  }
  return config
}

type RoutingConfig = { rules?: { name?: string }[]; categories?: { name?: string }[]; fallback?: boolean }

function isDatabaseNode(type: string | undefined) {
  return type === 'integration.postgres' || type === 'integration.mysql' || type === 'integration.mariadb'
}

/** Output ports for a node; mirrors the server's `Node::output_ports`. */
export function hasRuntimePorts(type: NodeType | undefined) {
  return type?.dynamicOutputs && type.type !== 'ai.classify' && type.type !== 'core.switch' && !isDatabaseNode(type.type)
}

export function outputPorts(type: NodeType | undefined, config: Config, settings?: NodeSettings, runtimePorts?: string[]): string[] {
  let ports = runtimePorts ?? type?.outputs ?? [MAIN]
  if (type?.dynamicOutputs && !hasRuntimePorts(type)) {
    const cfg = config as RoutingConfig
    if (type?.type === 'ai.classify') {
      ports = [...(cfg.categories ?? []).map((_, i) => String(i)), 'other']
    } else if (isDatabaseNode(type?.type)) {
      ports = config.operation === 'select' && config.pagination === true ? [MAIN, 'page'] : [MAIN]
    } else {
      ports = (cfg.rules ?? []).map((_, i) => String(i))
      if (cfg.fallback) ports.push('fallback')
    }
  }
  const main = settings?.onError === OnError.CONTINUE
    || (settings?.emitEmptySuccess && ports.some((port) => port !== ERROR))
  if (main && !ports.includes(MAIN)) ports = [...ports, MAIN]
  if (settings?.onError === OnError.ERROR_OUTPUT && !ports.includes(ERROR)) ports = [...ports, ERROR]
  return ports
}

export function inputPorts(type: NodeType | undefined, config: Config = {}): string[] {
  if (!type) return [MAIN]
  const mode = config.mode
  if (type.type !== 'core.merge' || (mode !== undefined && mode !== 'append' && mode !== 'chooseBranch')) {
    return type.inputs
  }
  const raw = config.inputCount
  const count = typeof raw === 'string' && /^\d+$/.test(raw) ? Number(raw) : raw
  if (typeof count !== 'number' || !Number.isInteger(count) || count < 2 || count > 16) return type.inputs
  return Array.from({ length: count }, (_, index) => `input${index + 1}`)
}

export function bypassPort(type: NodeType | undefined, config: Config, runtimePorts?: string[]) {
  if (!type || type.trigger || !inputPorts(type, config).length || (hasRuntimePorts(type) && !runtimePorts)) return undefined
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
  if (port === 'leftOnly') return 'Left only'
  if (port === 'equal') return 'Equal'
  if (port === 'changed') return 'Changed'
  if (port === 'rightOnly') return 'Right only'
  const input = /^input(\d+)$/.exec(port)
  return input ? `Input ${input[1]}` : port
}
