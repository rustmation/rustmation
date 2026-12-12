import type { GuideArticle } from '../topics'

export default {
  intro: 'Find recent workflow runs and open them to see what happened. This page is available to operators and higher roles.',
  sections: [
    {
      title: 'Find a run',
      steps: [
        'Use Flow, Status, Trigger source, and Created to narrow the results. The summary describes the runs matching the selected filters and time range.',
        'Choose Refresh for new results or Clear filters to broaden the list again.',
      ],
    },
    {
      title: 'Investigate a failure',
      id: 'failure',
      steps: [
        'Set Status to Failed and select Open on the run you want.',
        'In the read-only execution view, read the banner. If it names a failed node, choose Show node to see the error and any retained node data. Use Copy error when you need to share the details.',
        'If the run has no error or its data was discarded, use the information still shown in the execution, such as the run status and time.',
      ],
      figures: [{
        file: 'execution-failure.png',
        width: 555,
        height: 94,
        alt: 'Failed execution banner for HTTP Request with a 404 message and Show node and Copy error controls.',
        caption: 'The error banner shows why the run failed. Show node opens the affected step.',
      }],
    },
  ],
} satisfies GuideArticle
