import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { authClient } from '@/api/client'
import { clearSession, csrfToken } from '@/api/session'
import type { User } from '@/gen/rustmation/v1/auth_pb'
import type { TenantMembership } from '@/gen/rustmation/v1/team_pb'

export const useAuthStore = defineStore('auth', () => {
  const user = ref<User>()
  const tenants = ref<TenantMembership[]>([])
  const activeTenant = computed(() => tenants.value.find(({ id }) => id === user.value?.tenantId))
  const loggedIn = computed(() => !!user.value)
  const installationAdmin = computed(() => user.value?.superAdmin === true)
  const administrator = computed(() => user.value?.role === 'admin' || user.value?.role === 'owner')
  const editor = computed(() => administrator.value || user.value?.role === 'editor')
  const operator = computed(() => editor.value || user.value?.role === 'operator')

  async function login(email: string, password: string) {
    clearSession()
    const res = await authClient.login({ email, password, browserSession: true })
    user.value = res.user
  }

  /** Loads the current user once per page load; clears an expired session. */
  async function restore() {
    if (!csrfToken() || user.value) return
    try {
      user.value = (await authClient.getCurrentUser({})).user
    } catch {
      clear()
    }
  }

  async function logout() {
    try {
      await authClient.logout({})
    } finally {
      clear()
    }
  }

  function clear() {
    clearSession()
    user.value = undefined
    tenants.value = []
  }

  return { user, tenants, activeTenant, loggedIn, installationAdmin, administrator, editor, operator, login, restore, logout, clear }
})
