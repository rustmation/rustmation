import type { GuideArticle } from '../topics'

export default {
  intro: 'Find and organize workflows in the current tenant, or start building a new one.',
  sections: [
    {
      title: 'Create or import a flow',
      steps: [
        'Select New flow to open an editor with a Start node. Open an existing flow by selecting its name.',
        'Use Import JSON for a flow or flow bundle file. Imported flows are drafts; review them in the editor before you publish or activate them.',
      ],
    },
    {
      title: 'Find and organize flows',
      paragraphs: [
        'Search by name, browse folders, or use the available filters. Use Save view to return to a particular set of filters.',
        'In both Folders and Flat list, the workflow icon marks a flow. Expand its sub-flow links to see the other flows it calls.',
        'Select a tag in the Tags column to filter the list. When a flow has more tags than shown, open its + count to see and select the rest.',
        'Use the row actions or select several flows to organize them together. Choose Archive to find flows taken out of normal use.',
      ],
    },
    {
      title: 'Check published flows',
      paragraphs: [
        'Operators and higher roles can choose Flow health next to Archive to check published versions, triggers, dependencies, and recent production activity, including for inactive flows.',
        'Editors and higher roles can use Export published flows on the Flow health page to download a bundle of published versions.',
      ],
    },
  ],
} satisfies GuideArticle
