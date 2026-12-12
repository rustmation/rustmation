import type { GuideArticle } from '../topics'

export default {
  intro: 'See the workers that report to this installation and whether they are available to process workflows.',
  sections: [
    { title: 'Check worker status', steps: ['Use Refresh, then compare the reported workers and their last heartbeat times.', 'If a worker is stale or missing and runs remain queued, check the worker process and its connection to the installation. Use System overview to check for broader problems.'] },
  ],
} satisfies GuideArticle
