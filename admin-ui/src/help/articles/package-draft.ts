import type { GuideArticle } from '../topics'

export default {
  intro: 'Prepare the next version of a reusable package. Changes here leave installed releases intact.',
  sections: [
    { title: 'Build and test the package', steps: ['Add or open a member flow and save its draft in the flow editor. Organize members in folders if the package has several flows.', 'Configure public entry points so callers know which inputs to send and which result fields they will get back.', 'Test a saved member directly from the package draft. Private members can be tested even if you have not exposed them as entry points.'] },
    { title: 'Publish a new release', steps: ['Choose Save package draft, then Review release to check the contents and next version number.', 'Use Publish to create the version shown in the review. Existing callers stay pinned to their selected release.'] },
  ],
} satisfies GuideArticle
