import { Code, ConnectError } from '@connectrpc/connect'
import { shallowReadonly, shallowRef } from 'vue'

import { isCurrentRequestError } from '@/api/client'

import { errorReport, type ErrorDetail } from './errorText'

type ErrorOptions = { message?: string } | { error: unknown; message?: string; validationHint?: string }
type ErrorNotification = {
  id: number
  title: string
  message: string
  details: readonly ErrorDetail[]
}

const notifications = shallowRef<readonly ErrorNotification[]>([])
const announcement = shallowRef<{ id: number; text: string }>()
export const openErrors = shallowReadonly(notifications)
export const errorAnnouncement = shallowReadonly(announcement)
let nextId = 0

export function notifyError(title: string, options: ErrorOptions = {}) {
  const failure = 'error' in options ? options.error : undefined
  if (failure instanceof DOMException && failure.name === 'AbortError') return

  let message = options.message ?? ''
  const details: ErrorDetail[] = []
  if (failure instanceof ConnectError) {
    if (!isCurrentRequestError(failure) || failure.code === Code.Canceled) return
    // Transport errors can have synthesized status codes and browser exception text.
    // Use the gRPC message only when a response actually carried gRPC status.
    if (failure.metadata.has('grpc-status') || failure.metadata.has('grpc-status-details-bin')) {
      message ||= failure.rawMessage.trim() || 'The server did not provide an error message.'
      const code = Code[failure.code]
      if (code) details.push({ label: 'gRPC status', value: code })
      if (failure.code === Code.InvalidArgument && 'validationHint' in options && options.validationHint) {
        details.push({ label: 'Next step', value: options.validationHint })
      }
    } else {
      message ||= 'The request could not be completed.'
    }

    if (failure.code === Code.Unavailable || failure.cause instanceof TypeError) {
      details.push({ label: 'Next step', value: 'Check your connection or whether the service is available.' })
    }
  }

  const report = errorReport(title, message, details)
  if (notifications.value.some((entry) => errorReport(entry.title, entry.message, entry.details) === report)) return
  const id = ++nextId
  notifications.value = [...notifications.value, { id, title, message, details }]
  announcement.value = { id, text: [title, message.split(/\r\n?|\n/, 1)[0]?.slice(0, 160)].filter(Boolean).join('. ') }
}

export function dismissError(id: number) {
  notifications.value = notifications.value.filter((error) => error.id !== id)
  if (!notifications.value.length) announcement.value = undefined
}

export function clearErrors() {
  notifications.value = []
  announcement.value = undefined
}
