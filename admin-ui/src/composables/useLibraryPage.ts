import { onScopeDispose, ref, shallowRef } from 'vue'

import { errorMessage } from '@/api/client'

export function useLibraryPage<T>(
  fetchPage: (offset: number, signal: AbortSignal) => Promise<{ items: T[]; nextOffset?: number }>,
) {
  const items = shallowRef<T[]>([])
  const nextOffset = ref<number>()
  const pending = ref(false)
  const error = ref('')
  let request: AbortController | undefined

  async function load(offset = 0) {
    request?.abort()
    const controller = new AbortController()
    request = controller
    pending.value = true
    error.value = ''
    try {
      const page = await fetchPage(offset, controller.signal)
      if (controller.signal.aborted) return
      items.value = offset ? [...items.value, ...page.items] : page.items
      nextOffset.value = page.nextOffset
    } catch (failure) {
      if (!controller.signal.aborted) error.value = errorMessage(failure)
    } finally {
      if (!controller.signal.aborted) pending.value = false
    }
  }

  function restart() {
    items.value = []
    nextOffset.value = undefined
    return load()
  }

  onScopeDispose(() => request?.abort())
  return { items, nextOffset, pending, error, load, restart }
}
