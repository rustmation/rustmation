import type { GuideArticle } from '../topics'

export default {
  intro: 'Open Admin settings from the account menu to manage settings for the active tenant or for the whole installation.',
  sections: [
    { title: 'Find the right section', paragraphs: ['Use the settings navigation. On a narrow display select Admin settings to show the section list. Team, Plugins, Environment variables, Git sync, and MCP workflow endpoints apply to the active tenant.'] },
    { title: 'Understand what you can see', paragraphs: ['Tenant administrators and owners see tenant settings. Installation administrators see installation-wide sections such as System overview, Workers, and Tenants. The menu shows only the sections you can open. Check the active tenant before changing tenant settings.'] },
  ],
} satisfies GuideArticle
