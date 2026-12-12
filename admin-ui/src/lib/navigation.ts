import { Activity, Braces, Building2, ClipboardCheck, GitBranch, History, KeyRound, ListTree, Package, Palette, Plug, Server, Settings, SlidersHorizontal, Table2, Terminal, Ticket, Users, Workflow, type LucideIcon } from '@lucide/vue'
import type { RouteComponent } from 'vue-router'

import type { useAuthStore } from '@/stores/auth'

type NavigationAuth = Pick<ReturnType<typeof useAuthStore>, 'operator' | 'editor' | 'administrator' | 'installationAdmin'>

interface NavigationEntry {
  to: string
  label: string
  icon: LucideIcon
  visible: (auth: NavigationAuth) => boolean
  group: 'primary' | 'account'
}

export const adminSettingsPath = '/admin/settings'

interface AdminSettingsSection {
  path: string
  label: string
  icon: LucideIcon
  access: 'administrator' | 'installationAdmin'
  component: () => Promise<RouteComponent>
}

export const adminSettingsSections: readonly AdminSettingsSection[] = [
  { path: 'team', label: 'Team', icon: Users, access: 'administrator', component: () => import('@/views/TeamView.vue') },
  { path: 'plugins', label: 'Plugins', icon: Plug, access: 'administrator', component: () => import('@/views/PluginsView.vue') },
  { path: 'environment-variables', label: 'Environment variables', icon: Braces, access: 'administrator', component: () => import('@/views/EnvironmentVariablesView.vue') },
  { path: 'git-sync', label: 'Git sync', icon: GitBranch, access: 'administrator', component: () => import('@/views/GitSyncView.vue') },
  { path: 'workflow-endpoints', label: 'MCP workflow endpoints', icon: Workflow, access: 'administrator', component: () => import('@/views/WorkflowEndpointsView.vue') },
  { path: 'system', label: 'System overview', icon: Activity, access: 'installationAdmin', component: () => import('@/views/SystemView.vue') },
  { path: 'workers', label: 'Workers', icon: Server, access: 'installationAdmin', component: () => import('@/views/WorkersView.vue') },
  { path: 'tenants', label: 'Tenants', icon: Building2, access: 'installationAdmin', component: () => import('@/views/TenantsView.vue') },
  { path: 'deployment-environment', label: 'Deployment environment', icon: Terminal, access: 'installationAdmin', component: () => import('@/views/DeploymentEnvironmentView.vue') },
  { path: 'appearance', label: 'Platform appearance', icon: Palette, access: 'installationAdmin', component: () => import('@/views/PlatformAppearanceView.vue') },
]

export function visibleAdminSettings(auth: NavigationAuth) {
  return adminSettingsSections.filter(({ access }) => auth[access])
}

export const navigation: readonly NavigationEntry[] = [
  { to: '/flows', label: 'Flows', icon: Workflow, visible: () => true, group: 'primary' },
  { to: '/library', label: 'Library', icon: Package, visible: () => true, group: 'primary' },
  { to: '/tables', label: 'Tables', icon: Table2, visible: () => true, group: 'primary' },
  { to: '/published-fleet', label: 'Published fleet', icon: ListTree, visible: (auth) => auth.operator, group: 'primary' },
  { to: '/executions', label: 'Executions', icon: History, visible: (auth) => auth.operator, group: 'primary' },
  { to: '/approvals', label: 'Approvals', icon: ClipboardCheck, visible: (auth) => auth.operator, group: 'primary' },
  { to: '/credentials', label: 'Credentials', icon: KeyRound, visible: (auth) => auth.editor, group: 'primary' },
  { to: '/environments', label: 'Environments', icon: SlidersHorizontal, visible: (auth) => auth.editor, group: 'primary' },
  { to: adminSettingsPath, label: 'Admin settings', icon: Settings, visible: (auth) => visibleAdminSettings(auth).length > 0, group: 'account' },
  { to: '/api-tokens', label: 'API tokens', icon: Ticket, visible: () => true, group: 'account' },
]
