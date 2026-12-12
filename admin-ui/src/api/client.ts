import { Code, ConnectError, createClient, type Interceptor } from '@connectrpc/connect'
import { createGrpcWebTransport } from '@connectrpc/connect-web'

import { AuthService } from '@/gen/wormation/v1/auth_pb'
import { AssistantService } from '@/gen/wormation/v1/assistant_pb'
import { CredentialService } from '@/gen/wormation/v1/credential_pb'
import { FlowService } from '@/gen/wormation/v1/flow_pb'
import { FlowPackageService } from '@/gen/wormation/v1/flow_package_pb'
import { PluginService } from '@/gen/wormation/v1/plugin_pb'
import { RunService } from '@/gen/wormation/v1/run_pb'
import { SystemService } from '@/gen/wormation/v1/system_pb'
import { TableService } from '@/gen/wormation/v1/table_pb'
import { TeamService } from '@/gen/wormation/v1/team_pb'
import { VersionService } from '@/gen/wormation/v1/version_pb'
import { WorkflowEndpointService } from '@/gen/wormation/v1/workflow_endpoint_pb'

import { csrfToken, sessionExpired } from './session'

const requestSessions = new WeakMap<ConnectError, string>()

/** Ignore failures from requests that outlived their authenticated session. */
export function isCurrentRequestError(error: ConnectError): boolean {
  const session = requestSessions.get(error)
  return session === undefined || session === csrfToken()
}

// The session cookie stays out of JavaScript. Only the CSRF proof is readable.
const auth: Interceptor = (next) => async (req) => {
  const token = csrfToken()
  if (token) req.header.set('x-csrf-token', token)
  try {
    return await next(req)
  } catch (err) {
    const error = ConnectError.from(err)
    if (token) {
      requestSessions.set(error, token)
      if (error.code === Code.Unauthenticated && isCurrentRequestError(error)) sessionExpired()
    }
    throw error
  }
}

const transport = createGrpcWebTransport({
  baseUrl: import.meta.env.VITE_API_BASE_URL || window.location.origin,
  interceptors: [auth],
  fetch: (input, init) => fetch(input, { ...init, credentials: 'same-origin' }),
})

export const authClient = createClient(AuthService, transport)
export const assistantClient = createClient(AssistantService, transport)
export const credentialClient = createClient(CredentialService, transport)
export const flowClient = createClient(FlowService, transport)
export const packageClient = createClient(FlowPackageService, transport)
export const pluginClient = createClient(PluginService, transport)
export const runClient = createClient(RunService, transport)
export const systemClient = createClient(SystemService, transport)
export const tableClient = createClient(TableService, transport)
export const teamClient = createClient(TeamService, transport)
export const versionClient = createClient(VersionService, transport)
export const workflowEndpointClient = createClient(WorkflowEndpointService, transport)

/** Human-readable message of an API error. */
export function errorMessage(err: unknown): string {
  return ConnectError.from(err).rawMessage
}
