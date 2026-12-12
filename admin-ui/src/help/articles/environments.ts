import type { GuideArticle } from '../topics'

export default {
  intro: 'Look up non-secret variables for an environment and move workflow drafts between installations or tenants as bundles.',
  sections: [
    { title: 'Look up a variable', paragraphs: ['Choose an environment to see the values available to expressions such as $vars.base_url. Tenant administrators can use Manage variables to edit them. Store secrets under Credentials.'] },
    { title: 'Move drafts with a bundle', steps: ['For Export bundle, select specific flows or leave the list empty for all drafts. Include variables only when you want to export the chosen source environment’s non-secret values.', 'For Import bundle, choose a target environment and a bundle JSON file. All imports create inactive drafts. A tenant administrator must import a bundle that contains variables.'] },
  ],
} satisfies GuideArticle
