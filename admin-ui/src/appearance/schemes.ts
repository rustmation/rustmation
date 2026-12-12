import { DarkColorScheme, LightColorScheme } from '@/gen/wormation/v1/system_pb'

export interface Scheme {
  id: string
  label: string
}

const lightCatalog = {
  [LightColorScheme.DEFAULT]: { id: 'default-light', label: 'Default' },
  [LightColorScheme.TOKYO_NIGHT_DAY]: { id: 'tokyo-night-day', label: 'Tokyo Day' },
  [LightColorScheme.CATPPUCCIN_LATTE]: { id: 'catppuccin-latte', label: 'Catppuccin Latte' },
  [LightColorScheme.SOLARIZED_LIGHT]: { id: 'solarized-light', label: 'Solarized Light' },
  [LightColorScheme.MODERN_PULSE_LIGHT]: { id: 'modern-pulse-light', label: 'Modern Pulse Light' },
  [LightColorScheme.WORMATIA]: { id: 'wormatia-light', label: 'Wormatia' },
} as const satisfies Record<Exclude<LightColorScheme, LightColorScheme.UNSPECIFIED>, Scheme>

const darkCatalog = {
  [DarkColorScheme.DEFAULT]: { id: 'default-dark', label: 'Default' },
  [DarkColorScheme.TOKYO_NIGHT_NIGHT]: { id: 'tokyo-night-night', label: 'Tokyo Night' },
  [DarkColorScheme.CATPPUCCIN_FRAPPE]: { id: 'catppuccin-frappe', label: 'Catppuccin Frappé' },
  [DarkColorScheme.CATPPUCCIN_MACCHIATO]: { id: 'catppuccin-macchiato', label: 'Catppuccin Macchiato' },
  [DarkColorScheme.CATPPUCCIN_MOCHA]: { id: 'catppuccin-mocha', label: 'Catppuccin Mocha' },
  [DarkColorScheme.SOLARIZED_DARK]: { id: 'solarized-dark', label: 'Solarized Dark' },
  [DarkColorScheme.MODERN_PULSE_DARK]: { id: 'modern-pulse-dark', label: 'Modern Pulse Dark' },
  [DarkColorScheme.WORMATIA]: { id: 'wormatia-dark', label: 'Wormatia' },
} as const satisfies Record<Exclude<DarkColorScheme, DarkColorScheme.UNSPECIFIED>, Scheme>

export const lightSchemes = Object.values(LightColorScheme).flatMap((code) =>
  typeof code === 'number' && code !== LightColorScheme.UNSPECIFIED ? [{ ...lightCatalog[code], code }] : [],
)
export const darkSchemes = Object.values(DarkColorScheme).flatMap((code) =>
  typeof code === 'number' && code !== DarkColorScheme.UNSPECIFIED ? [{ ...darkCatalog[code], code }] : [],
)

type LightScheme = (typeof lightSchemes)[number]
type DarkScheme = (typeof darkSchemes)[number]

export interface PlatformSchemes {
  light: LightScheme
  dark: DarkScheme
}

export function platformSchemes(light?: LightColorScheme, dark?: DarkColorScheme): PlatformSchemes {
  return {
    light: lightSchemes.find(({ code }) => code === light)
      ?? { ...lightCatalog[LightColorScheme.DEFAULT], code: LightColorScheme.DEFAULT },
    dark: darkSchemes.find(({ code }) => code === dark)
      ?? { ...darkCatalog[DarkColorScheme.DEFAULT], code: DarkColorScheme.DEFAULT },
  }
}
