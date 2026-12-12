import type { GuideArticle } from '../topics'

export default {
  intro: 'Use Library to find reusable flow packages and their installed releases. Editors can also prepare drafts and publish new releases.',
  sections: [
    {
      title: 'Browse Packages',
      id: 'packages',
      steps: [
        'Open Packages and use Search library. Select the package to see its release history.',
        'When you configure a Call Package Entry node, choose the package, exact release, and entry point. Publishing a newer release does not change callers pinned to an earlier one.',
        'Use Import package to preview a package file before you install it. Use the release actions to export a release.',
      ],
    },
    {
      title: 'Work with Drafts',
      id: 'drafts',
      steps: [
        'Open Drafts to see editable packages. Use Open draft to edit one, or use New package to start a new draft.',
        'Review and publish from the package draft page. The new release appears under Packages while the draft remains editable.',
      ],
      figures: [{
        file: 'library-drafts.png',
        width: 640,
        height: 295,
        alt: 'Library with the Drafts tab selected beside Packages and an Order checks draft listed.',
        caption: 'Switch between installed Packages and editable Drafts. Open draft takes you to the package editor.',
      }],
    },
  ],
} satisfies GuideArticle
