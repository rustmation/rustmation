import { create } from '@bufbuild/protobuf'
import { createPinia, setActivePinia } from 'pinia'
import { describe, expect, it } from 'vitest'

import { UserSchema } from '@/gen/rustmation/v1/auth_pb'
import { router } from '@/router'
import { useAuthStore } from '@/stores/auth'

import { navigation } from './navigation'

describe('role-aware navigation', () => {
  it.each([
    { role: 'viewer', primary: ['/flows'], settings: ['/api-tokens'] },
    { role: 'operator', primary: ['/flows'], settings: ['/api-tokens'] },
    { role: 'editor', primary: ['/flows', '/credentials', '/environments'], settings: ['/api-tokens'] },
    { role: 'admin', primary: ['/flows', '/credentials', '/environments'], settings: ['/api-tokens', '/plugins', '/team'] },
    { role: 'owner', primary: ['/flows', '/credentials', '/environments'], settings: ['/api-tokens', '/plugins', '/team'] },
    { role: 'viewer', superAdmin: true, primary: ['/flows'], settings: ['/api-tokens', '/system'] },
  ])('shows the expected entries for $role (installation admin: $superAdmin)', async ({ role, superAdmin = false, primary, settings }) => {
    setActivePinia(createPinia())
    const auth = useAuthStore()
    auth.user = create(UserSchema, { role, superAdmin })
    const visible = navigation.filter((entry) => entry.visible(auth))

    expect(visible.filter((entry) => entry.group === 'primary').map((entry) => entry.to)).toEqual(primary)
    expect(visible.filter((entry) => entry.group === 'settings').map((entry) => entry.to)).toEqual(settings)

    for (const entry of navigation) {
      expect(router.resolve(entry.to).meta.title, entry.to).toBe(entry.label)
      await router.push(entry.to)
      expect(router.currentRoute.value.path, entry.to).toBe(entry.visible(auth) ? entry.to : '/flows')
    }
  })
})
