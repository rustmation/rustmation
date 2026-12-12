import type { GuideArticle } from '../topics'

export default {
  intro: 'Connect the current tenant to a Git repository so you can export published workflows and bring remote changes into drafts.',
  sections: [
    {
      title: 'Configure the repository',
      steps: [
        'Set Repository HTTPS URL, Branch, Repository credential, and Environment for new drafts.',
        'Enable Push on publish if this tenant should push automatically after publishing. Select Save Git configuration.',
      ],
    },
    {
      title: 'Run and review a sync',
      paragraphs: [
        'Choose Push published flows or Pull drafts. Check the job status to see what happened. A pull creates or updates drafts; review them in Flows before publishing.',
      ],
    },
  ],
} satisfies GuideArticle
