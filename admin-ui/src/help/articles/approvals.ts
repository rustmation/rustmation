import type { GuideArticle } from '../topics'

export default {
  intro: 'Review decisions a workflow is waiting for and see the status of requests assigned to you.',
  sections: [
    { title: 'Review and decide', steps: ['Find the request on Approvals, or open it from its run. Read the title, message, and any workflow context before you decide.', 'Select Approve or Reject and confirm your choice. The decision is recorded for the workflow to use.'] },
    { title: 'When a request is missing', paragraphs: ['Use Refresh if the workflow has just started. A run link only shows requests you are allowed to review. Completed requests display their recorded result instead of decision buttons.'] },
  ],
} satisfies GuideArticle
