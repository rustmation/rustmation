import { describe, expect, it } from 'vitest'

import { DarkColorScheme, LightColorScheme } from '@/gen/rustmation/v1/system_pb'

import { parsePreferences, resolveAppearance } from './preferences'
import { platformSchemes } from './schemes'

const defaults = platformSchemes(LightColorScheme.MODERN_PULSE_LIGHT, DarkColorScheme.SOLARIZED_DARK)

describe('appearance preferences', () => {
  it('uses the original palettes in an unconfigured installation', () => {
    const preferences = parsePreferences(null)
    expect(resolveAppearance(preferences, platformSchemes(), false).scheme.id).toBe('default-light')
    expect(resolveAppearance(preferences, platformSchemes(), true).scheme.id).toBe('default-dark')
  })

  it('follows independent platform defaults in System mode', () => {
    expect(resolveAppearance({ mode: 'system' }, defaults, false).scheme.id).toBe('modern-pulse-light')
    expect(resolveAppearance({ mode: 'system' }, defaults, true).scheme.id).toBe('solarized-dark')
  })

  it('remembers a personal selection for each mode and ignores the OS in explicit modes', () => {
    const preferences = parsePreferences('{"mode":"system","lightScheme":"catppuccin-latte","darkScheme":"catppuccin-mocha"}')
    expect(resolveAppearance(preferences, defaults, false).scheme.id).toBe('catppuccin-latte')
    expect(resolveAppearance(preferences, defaults, true).scheme.id).toBe('catppuccin-mocha')
    expect(resolveAppearance({ ...preferences, mode: 'light' }, defaults, true).scheme.id).toBe('catppuccin-latte')
    expect(resolveAppearance({ ...preferences, mode: 'dark' }, defaults, false).scheme.id).toBe('catppuccin-mocha')
  })

  it('allows the built-in Default to override a platform scheme for just one mode', () => {
    const preferences = parsePreferences('{"mode":"system","darkScheme":"default-dark"}')
    expect(resolveAppearance(preferences, defaults, false).scheme.id).toBe('modern-pulse-light')
    expect(resolveAppearance(preferences, defaults, true).scheme.id).toBe('default-dark')
  })

  it('falls back independently when a stored choice is invalid or for the wrong mode', () => {
    const preferences = parsePreferences('{"mode":"auto","lightScheme":"catppuccin-mocha","darkScheme":"tokyo-night-night"}')
    expect(preferences.mode).toBe('system')
    expect(resolveAppearance(preferences, defaults, false).scheme.id).toBe('modern-pulse-light')
    expect(resolveAppearance(preferences, defaults, true).scheme.id).toBe('tokyo-night-night')
    expect(parsePreferences('broken')).toEqual({ mode: 'system' })
  })

  it('uses the built-in palette when a platform default is unspecified', () => {
    expect(platformSchemes(LightColorScheme.UNSPECIFIED, DarkColorScheme.MODERN_PULSE_DARK))
      .toMatchObject({ light: { id: 'default-light' }, dark: { id: 'modern-pulse-dark' } })
  })
})
