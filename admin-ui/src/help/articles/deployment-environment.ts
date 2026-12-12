import type { GuideArticle } from '../topics'

export default {
  intro: 'Inspect supported deployment environment variables and their values on the server replica that answered your request.',
  sections: [
    { title: 'Find a setting', steps: ['Filter by variable or component. Check Value on this server to see if the variable is set, empty, not set, or masked.', 'Use Retry if configuration could not be loaded. A worker or another replica may have different settings, so check that component separately when diagnosing a discrepancy.'] },
    { title: 'Understand the scope', paragraphs: ['This is a read-only view of process environment settings. Command-line overrides and defaults are not shown. To set variables used by workflows, use Environment variables instead.'] },
  ],
} satisfies GuideArticle
