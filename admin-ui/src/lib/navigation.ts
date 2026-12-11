import { Activity, KeyRound, Plug, SlidersHorizontal, Ticket, Users, Workflow, type LucideIcon } from '@lucide/vue'

import type { useAuthStore } from '@/stores/auth'

type NavigationAuth = Pick<ReturnType<typeof useAuthStore>, 'editor' | 'administrator' | 'installationAdmin'>

interface NavigationEntry {
  to: string
  label: string
  icon: LucideIcon
  visible: (auth: NavigationAuth) => boolean
  group: 'primary' | 'settings'
}

export const navigation: readonly NavigationEntry[] = [
  { to: '/flows', label: 'Flows', icon: Workflow, visible: () => true, group: 'primary' },
  { to: '/credentials', label: 'Credentials', icon: KeyRound, visible: (auth) => auth.editor, group: 'primary' },
  { to: '/environments', label: 'Environments', icon: SlidersHorizontal, visible: (auth) => auth.editor, group: 'primary' },
  { to: '/api-tokens', label: 'API tokens', icon: Ticket, visible: () => true, group: 'settings' },
  { to: '/plugins', label: 'Plugins', icon: Plug, visible: (auth) => auth.administrator, group: 'settings' },
  { to: '/team', label: 'Team', icon: Users, visible: (auth) => auth.administrator, group: 'settings' },
  { to: '/system', label: 'System', icon: Activity, visible: (auth) => auth.installationAdmin, group: 'settings' },
]
