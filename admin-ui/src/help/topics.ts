export interface GuideFigure {
  file: string
  width: number
  height: number
  alt: string
  caption: string
}

export interface GuideArticle {
  intro: string
  sections: readonly {
    title: string
    id?: string
    paragraphs?: readonly string[]
    steps?: readonly string[]
    figures?: readonly GuideFigure[]
  }[]
}

interface GuideTopic {
  title: string
  slug: string
  public?: boolean
  load: () => Promise<{ default: GuideArticle }>
}

export const topics = {
  home: { title: 'Guide contents', slug: '', public: true, load: () => import('./articles/home') },
  flows: { title: 'Flows', slug: 'flows', load: () => import('./articles/flows') },
  'flow-archive': { title: 'Flow archive', slug: 'flows/archive', load: () => import('./articles/flow-archive') },
  'flow-health': { title: 'Flow health', slug: 'flows/health', load: () => import('./articles/flow-health') },
  flow: { title: 'Flow editor', slug: 'flows/editor', load: () => import('./articles/flow') },
  library: { title: 'Library', slug: 'library', load: () => import('./articles/library') },
  'package-draft': { title: 'Package draft', slug: 'library/package-draft', load: () => import('./articles/package-draft') },
  tables: { title: 'Tables', slug: 'tables', load: () => import('./articles/tables') },
  'internal-table': { title: 'Table', slug: 'tables/table', load: () => import('./articles/internal-table') },
  executions: { title: 'Executions', slug: 'executions', load: () => import('./articles/executions') },
  approvals: { title: 'Approvals', slug: 'approvals', load: () => import('./articles/approvals') },
  credentials: { title: 'Credentials', slug: 'credentials', load: () => import('./articles/credentials') },
  environments: { title: 'Environments', slug: 'environments', load: () => import('./articles/environments') },
  'admin-settings': { title: 'Admin settings', slug: 'admin-settings', load: () => import('./articles/admin-settings') },
  team: { title: 'Team', slug: 'admin-settings/team', load: () => import('./articles/team') },
  plugins: { title: 'Plugins', slug: 'admin-settings/plugins', load: () => import('./articles/plugins') },
  'environment-variables': { title: 'Environment variables', slug: 'admin-settings/environment-variables', load: () => import('./articles/environment-variables') },
  'git-sync': { title: 'Git sync', slug: 'admin-settings/git-sync', load: () => import('./articles/git-sync') },
  'workflow-endpoints': { title: 'MCP workflow endpoints', slug: 'admin-settings/workflow-endpoints', load: () => import('./articles/workflow-endpoints') },
  system: { title: 'System overview', slug: 'admin-settings/system', load: () => import('./articles/system') },
  workers: { title: 'Workers', slug: 'admin-settings/workers', load: () => import('./articles/workers') },
  tenants: { title: 'Tenants', slug: 'admin-settings/tenants', load: () => import('./articles/tenants') },
  'deployment-environment': { title: 'Deployment environment', slug: 'admin-settings/deployment-environment', load: () => import('./articles/deployment-environment') },
  appearance: { title: 'Platform appearance', slug: 'admin-settings/appearance', load: () => import('./articles/appearance') },
  'api-tokens': { title: 'API tokens', slug: 'api-tokens', load: () => import('./articles/api-tokens') },
  account: { title: 'Account controls', slug: 'account', load: () => import('./articles/account') },
  login: { title: 'Sign in', slug: 'sign-in', public: true, load: () => import('./articles/login') },
  invite: { title: 'Invitation', slug: 'invitation', public: true, load: () => import('./articles/invite') },
  'dev-icons': { title: 'Icon gallery', slug: 'dev/icons', public: true, load: () => import('./articles/dev-icons') },
} satisfies Record<string, GuideTopic>

export type GuideTopicId = keyof typeof topics

export interface GuideDestination {
  topic: GuideTopicId
  section?: string
}

const bySlug = new Map<string, GuideTopicId>()
for (const topic in topics) {
  if (isGuideTopicId(topic) && (import.meta.env.DEV || topic !== 'dev-icons')) {
    bySlug.set(topics[topic].slug, topic)
  }
}

export function isGuideTopicId(topic: string): topic is GuideTopicId {
  return Object.hasOwn(topics, topic)
}

export function guideDestination(param: string | string[] | undefined, hash: string): GuideDestination | undefined {
  const topic = bySlug.get(Array.isArray(param) ? param.join('/') : (param ?? ''))
  return topic ? { topic, section: hash.slice(1) || undefined } : undefined
}

export function guideIsPublic(destination: GuideDestination | undefined): boolean {
  if (!destination) return true
  const topic: GuideTopic = topics[destination.topic]
  return topic.public === true
}

export function guideHref({ topic, section }: GuideDestination): string {
  const { slug } = topics[topic]
  return `/help${slug ? `/${slug}` : ''}${section ? `#${encodeURIComponent(section)}` : ''}`
}

export function opensGuideInPlace(event: MouseEvent): boolean {
  return !event.defaultPrevented && event.button === 0 && !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey
}
