import type { GuideArticle } from '../topics'

export default {
  intro: 'In Flows, select Flow health next to Archive to inspect published versions in the current tenant. The report includes inactive published flows. Draft-only flows are not listed.',
  sections: [
    {
      id: 'inspect',
      title: 'Inspect a published flow',
      steps: [
        'Find the flow and check its published version and Active or Inactive badge.',
        'Expand the row to review trigger health, dependencies, and recent production activity. Open the flow or its last retained production run to investigate further.',
      ],
    },
    {
      id: 'export',
      title: 'Export published flows',
      paragraphs: ['Editors and higher roles can use Export published flows to download the published versions in a single bundle. To export selected drafts, use the bundle action in Flows.'],
    },
  ],
} satisfies GuideArticle
