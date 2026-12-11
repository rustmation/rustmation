import { darkSchemes, lightSchemes, type PlatformSchemes, type Scheme } from './schemes'

export const appearanceStorageKey = 'rustmation.appearance'
export const modes = ['system', 'light', 'dark'] as const
export type Mode = (typeof modes)[number]

export interface Preferences {
  mode: Mode
  lightScheme?: PlatformSchemes['light']['id']
  darkScheme?: PlatformSchemes['dark']['id']
}

export function modePreference(value: unknown): Mode {
  return modes.find((mode) => mode === value) ?? 'system'
}

export function parsePreferences(raw: string | null): Preferences {
  if (!raw) return { mode: 'system' }
  try {
    const value: unknown = JSON.parse(raw)
    if (!value || typeof value !== 'object') return { mode: 'system' }
    return {
      mode: modePreference('mode' in value && value.mode),
      lightScheme: lightSchemes.find(({ id }) => 'lightScheme' in value && value.lightScheme === id)?.id,
      darkScheme: darkSchemes.find(({ id }) => 'darkScheme' in value && value.darkScheme === id)?.id,
    }
  } catch {
    return { mode: 'system' }
  }
}

export function resolveAppearance(preferences: Preferences, defaults: PlatformSchemes, prefersDark: boolean): {
  mode: 'light' | 'dark'
  scheme: Scheme
} {
  const dark = preferences.mode === 'dark' || (preferences.mode === 'system' && prefersDark)
  if (dark) {
    return { mode: 'dark', scheme: darkSchemes.find(({ id }) => id === preferences.darkScheme) ?? defaults.dark }
  }
  return { mode: 'light', scheme: lightSchemes.find(({ id }) => id === preferences.lightScheme) ?? defaults.light }
}
