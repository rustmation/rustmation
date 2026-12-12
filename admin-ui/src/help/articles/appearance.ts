import type { GuideArticle } from '../topics'

export default {
  intro: 'Set the default theme and branding for this installation. This page requires installation administrator access.',
  sections: [
    {
      title: 'Change the installation logo',
      steps: [
        'Under Instance logo, select Choose logo and pick a PNG, JPEG, or WebP file.',
        'Review the resize preview, then select Save logo. The logo appears in the header, on sign-in, and on invitations.',
        'Choose Reset to default logo to restore the Wormation logo.',
      ],
    },
    {
      title: 'Set the default theme',
      paragraphs: [
        'Choose Default light scheme and Default dark scheme, then select Save platform defaults. For a theme that only affects your browser, use Appearance in the account menu.',
        'Select Wormatia in both lists to use the club’s red palette in light and dark mode.',
      ],
    },
  ],
} satisfies GuideArticle
