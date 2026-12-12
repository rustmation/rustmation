import { createRouter, createWebHistory } from 'vue-router'

import { onSessionExpired } from './api/session'
import { adminSettingsPath, adminSettingsSections, visibleAdminSettings } from './lib/navigation'
import { setPageTitle } from './lib/pageTitle'
import { useAuthStore } from './stores/auth'

declare module 'vue-router' {
  interface RouteMeta {
    title?: string
    public?: boolean
    editor?: boolean
    operator?: boolean
    settingsAccess?: (typeof adminSettingsSections)[number]['access']
  }
}

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', redirect: '/flows' },
    { path: '/login', name: 'login', component: () => import('./views/LoginView.vue'), meta: { title: 'Sign in', public: true } },
    { path: '/invite', name: 'invite', component: () => import('./views/InvitationView.vue'), meta: { title: 'Invitation', public: true } },
    {
      path: '/flows',
      children: [
        { path: '', name: 'flows', component: () => import('./views/FlowList.vue'), meta: { title: 'Flows' } },
        { path: 'archive', name: 'flow-archive', component: () => import('./views/FlowArchiveView.vue'), meta: { title: 'Flow archive' } },
        { path: 'health', name: 'flow-health', component: () => import('./views/FlowHealthView.vue'), meta: { title: 'Flow health', operator: true } },
        { path: ':id', name: 'flow', component: () => import('./views/FlowEditor.vue'), props: true, meta: { title: 'Flow editor' } },
      ],
    },
    { path: '/executions', name: 'executions', component: () => import('./views/ExecutionsView.vue'), meta: { title: 'Executions', operator: true } },
    { path: '/tables', name: 'tables', component: () => import('./views/TablesView.vue'), meta: { title: 'Tables' } },
    { path: '/tables/:id', name: 'internal-table', component: () => import('./views/InternalTableView.vue'), props: true, meta: { title: 'Table' } },
    { path: '/library', name: 'library', component: () => import('./views/LibraryView.vue'), meta: { title: 'Library' } },
    { path: '/library/drafts/:name', name: 'package-draft', component: () => import('./views/PackageDraftView.vue'), props: true, meta: { title: 'Package draft', editor: true } },
    { path: '/published-fleet', redirect: { name: 'flow-health' } },
    { path: '/approvals', name: 'approvals', component: () => import('./views/ApprovalsView.vue'), meta: { title: 'Approvals', operator: true } },
    { path: '/credentials', name: 'credentials', component: () => import('./views/CredentialsView.vue'), meta: { title: 'Credentials', editor: true } },
    { path: '/environments', name: 'environments', component: () => import('./views/EnvironmentsView.vue'), meta: { title: 'Environments', editor: true } },
    { path: '/api-tokens', name: 'api-tokens', component: () => import('./views/ApiTokensView.vue'), meta: { title: 'API tokens' } },
    {
      path: adminSettingsPath,
      name: 'admin-settings',
      component: () => import('./views/AdminSettingsLayout.vue'),
      meta: { title: 'Admin settings' },
      children: adminSettingsSections.map(({ path, label, access, component }) => ({
        path, name: path, component, meta: { title: label, settingsAccess: access },
      })),
    },
    { path: '/team', redirect: { name: 'team' } },
    { path: '/plugins', redirect: { name: 'plugins' } },
    { path: '/system', redirect: { name: 'system' } },
    // Review page for node icons, only in dev builds.
    ...(import.meta.env.DEV
      ? [{ path: '/dev/icons', name: 'dev-icons', component: () => import('./views/IconGalleryView.vue'), meta: { title: 'Icon gallery', public: true } }]
      : []),
  ],
})

// Only public routes can be opened without a session.
router.beforeEach(async (to) => {
  const auth = useAuthStore()
  await auth.restore()
  if (to.meta.public) return auth.loggedIn && to.name === 'login' ? '/flows' : true
  if (!auth.loggedIn) return { name: 'login', query: { redirect: to.fullPath } }
  if (to.name === 'admin-settings') {
    const [first] = visibleAdminSettings(auth)
    return first ? { name: first.path, query: to.query, hash: to.hash } : '/flows'
  }
  if (to.meta.settingsAccess && !auth[to.meta.settingsAccess]) return '/flows'
  if (to.meta.editor && !auth.editor) return '/flows'
  if (to.meta.operator && !auth.operator) return '/flows'
  return true
})

router.afterEach((to, _, failure) => {
  if (!failure) setPageTitle(to.meta.title)
})

onSessionExpired(() => {
  useAuthStore().clear()
  const current = router.currentRoute.value
  if (!current.meta.public) void router.push({ name: 'login', query: { redirect: current.fullPath } })
})
