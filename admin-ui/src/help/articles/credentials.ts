import type { GuideArticle } from '../topics'

export default {
  intro: 'Store connection details a workflow can use without putting passwords or tokens into its definition.',
  sections: [
    {
      title: 'Find credentials and the flows that use them',
      steps: [
        'Type folders start collapsed. Expand a folder to see its credentials and column headings, or choose Flat list to see credentials together. Searching or filtering opens folders with matching credentials.',
        'Select a count in Flow usage to see the linked flows. Draft and published labels tell you where the credential is referenced. A published flow can still use a credential after you remove it from the draft. Archived flows and package members also appear.',
        'Choose No flow references in the flow usage filter to find credentials without a saved flow reference. This filter does not check other uses, such as the assistant.',
      ],
    },
    {
      title: 'Check where secrets are stored',
      paragraphs: [
        'Secret storage shows Stored in Wormation for encrypted values kept in the platform, External secret for values fetched via external aliases, and Mixed when a credential uses both. No secret stored means the credential has neither.',
        'The label describes where secrets are kept, regardless of whether they can be read or the connection works. Use the secret storage filter to find credentials with a particular storage source.',
      ],
    },
    { title: 'Create a credential', steps: ['Select New credential and choose the type required by the node or service you want to connect to.', 'Enter a recognizable name and the required fields. Save it, then choose that credential in the node’s configuration. Some types offer a sign-in or connection step.'] },
    { title: 'Update or remove a credential', paragraphs: ['Administrators can use the credential’s actions menu to edit, test, authorize, or delete it, depending on the credential type. Before removing it, check where it is used and switch those flows to a replacement. Credentials belong to the current tenant. Use Environments for non-secret workflow variables.'] },
  ],
} satisfies GuideArticle
