import { inject, provide, shallowRef, type InjectionKey } from 'vue'

import type { GuideDestination } from './topics'

function createGuide() {
  const current = shallowRef<{ destination: GuideDestination | undefined }>()
  let opener: HTMLElement | null = null

  function open(destination: GuideDestination | undefined, trigger: HTMLElement) {
    opener = trigger
    current.value = { destination }
  }

  function navigate(destination: GuideDestination) {
    current.value = { destination }
  }

  function close() {
    current.value = undefined
  }

  function restoreFocus() {
    if (opener?.isConnected) opener.focus({ preventScroll: true })
    opener = null
  }

  return { current, open, navigate, close, restoreFocus }
}

const guideKey: InjectionKey<ReturnType<typeof createGuide>> = Symbol('user-guide')

export function provideGuide() {
  const guide = createGuide()
  provide(guideKey, guide)
  return guide
}

export function useGuide() {
  const guide = inject(guideKey)
  if (!guide) throw new Error('User Guide must be mounted inside the Admin UI')
  return guide
}
