import type { GuideArticle } from '../topics'

export default {
  intro: 'Check the health of the installation and see configuration or database issues that may need attention.',
  sections: [
    { title: 'Review health and configuration', steps: ['Start with the configuration checks. Read the details of an unhealthy check for the affected component and any suggested next step.', 'Use Refresh after changing a setting or when you need an up-to-date view. Check Workers if executions remain queued, and Deployment environment if a server setting looks wrong.'] },
    { title: 'Interpret the figures', paragraphs: ['System overview is an installation-wide snapshot. Database statistics can reset, so consider the displayed reset time when comparing counters.'] },
  ],
} satisfies GuideArticle
