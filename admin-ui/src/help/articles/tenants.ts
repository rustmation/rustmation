import type { GuideArticle } from '../topics'

export default {
  intro: 'Find tenants on this installation and create a separate workspace for another team.',
  sections: [
    { title: 'Find or create a tenant', steps: ['Filter the directory by name or slug to find an existing tenant.', 'To create one, enter its name and slug and select Create tenant. Use a meaningful slug so the tenant is easy to identify later.'] },
    { title: 'Work in the right tenant', paragraphs: ['Tenant workflows, credentials, tables, and other resources are separate. Use the tenant switcher for tenants you belong to. Manage a tenant’s membership from Team after selecting it.'] },
  ],
} satisfies GuideArticle
