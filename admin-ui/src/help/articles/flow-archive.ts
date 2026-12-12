import type { GuideArticle } from '../topics'

export default {
  intro: 'Find flows you retired from the regular list. Their saved versions and execution history remain available while archived.',
  sections: [
    { title: 'Restore a flow', steps: ['Find the archived flow and select Restore.', 'Open it from Flows and review whether you need to activate it again before expecting automatic production runs.'] },
    { title: 'Review permanent cleanup', paragraphs: ['If you have permission to permanently delete flows, preview the selected flows first. Review any dependencies that prevent cleanup. Permanent deletion cannot be undone.'] },
  ],
} satisfies GuideArticle
