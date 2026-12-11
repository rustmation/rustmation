import { base64Encode } from '@bufbuild/protobuf/wire'
import { defineStore } from 'pinia'
import { computed, onScopeDispose, ref, watch } from 'vue'

import { systemClient } from '@/api/client'
import { appearanceStorageKey, parsePreferences, resolveAppearance, type Preferences } from '@/appearance/preferences'
import { platformSchemes, type PlatformSchemes } from '@/appearance/schemes'
import type { AppearanceDefaults, InstanceLogo } from '@/gen/rustmation/v1/system_pb'

export const useAppearanceStore = defineStore('appearance', () => {
  const media = window.matchMedia('(prefers-color-scheme: dark)')
  const prefersDark = ref(media.matches)
  const preferences = ref<Preferences>(readPreferences())
  const defaults = ref<PlatformSchemes>(platformSchemes())
  const logoSrc = ref<string>()
  const resolved = computed(() => resolveAppearance(preferences.value, defaults.value, prefersDark.value))

  watch(resolved, ({ mode, scheme }) => {
    const root = document.documentElement
    root.classList.toggle('dark', mode === 'dark')
    root.dataset.scheme = scheme.id
    const color = getComputedStyle(root).getPropertyValue('--theme-color').trim()
    if (color) document.querySelector('meta[name="theme-color"]')?.setAttribute('content', color)
  }, { immediate: true, flush: 'sync' })

  function onSystemChange(event: MediaQueryListEvent) {
    prefersDark.value = event.matches
  }

  function onStorageChange(event: StorageEvent) {
    if (event.storageArea === window.localStorage && (event.key === appearanceStorageKey || event.key === null)) {
      preferences.value = parsePreferences(event.newValue)
    }
  }

  media.addEventListener('change', onSystemChange)
  window.addEventListener('storage', onStorageChange)
  onScopeDispose(() => {
    media.removeEventListener('change', onSystemChange)
    window.removeEventListener('storage', onStorageChange)
  })

  function setPreferences(next: Preferences) {
    preferences.value = next
    try {
      if (next.mode === 'system' && !next.lightScheme && !next.darkScheme) {
        window.localStorage.removeItem(appearanceStorageKey)
      } else {
        window.localStorage.setItem(appearanceStorageKey, JSON.stringify(next))
      }
    } catch {
      // The preference still applies for this page when storage is disabled.
    }
  }

  function setDefaults(next: AppearanceDefaults) {
    defaults.value = platformSchemes(next.lightScheme, next.darkScheme)
  }

  function setLogo(logo: InstanceLogo | undefined) {
    logoSrc.value = logo && logo.data.length > 0
      && ['image/png', 'image/jpeg', 'image/webp'].includes(logo.mimeType)
      ? `data:${logo.mimeType};base64,${base64Encode(logo.data)}`
      : undefined
  }

  async function loadDefaults() {
    const result = await systemClient.getAppearanceDefaults({}, { timeoutMs: 2000 })
    if (!result.defaults) throw new Error('The server did not return appearance defaults.')
    setDefaults(result.defaults)
    setLogo(result.logo)
  }

  return { preferences, defaults, logoSrc, resolved, setPreferences, loadDefaults, setDefaults, setLogo }
})

function readPreferences(): Preferences {
  try {
    return parsePreferences(window.localStorage.getItem(appearanceStorageKey))
  } catch {
    return { mode: 'system' }
  }
}
