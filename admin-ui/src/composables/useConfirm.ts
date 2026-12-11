import { reactive } from 'vue'

export type ConfirmOptions = {
  title: string
  message: string
  confirmLabel?: string
  destructive?: boolean
}

type Pending = ConfirmOptions & { open: boolean; resolve?: (ok: boolean) => void }

/** Shared state rendered by <ConfirmHost/> in App.vue. */
export const confirmState = reactive<Pending>({ open: false, title: '', message: '' })

/** Asks the user to confirm; resolves to true when confirmed. */
export function useConfirm() {
  return (options: ConfirmOptions) =>
    new Promise<boolean>((resolve) => {
      confirmState.resolve?.(false)
      Object.assign(confirmState, { confirmLabel: undefined, destructive: false }, options, { open: true, resolve })
    })
}

export function settleConfirm(ok: boolean) {
  confirmState.open = false
  confirmState.resolve?.(ok)
  confirmState.resolve = undefined
}
