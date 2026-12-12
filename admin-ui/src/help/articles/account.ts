import type { GuideArticle } from '../topics'

export default {
  intro: 'Use the header and account menu to change your working context and personal appearance.',
  sections: [
    { title: 'Switch tenants', paragraphs: ['If you belong to several tenants, select the active tenant in the header, or open the account menu on a smaller screen, and choose a different one. The app reloads in that tenant. Save any edits before switching.'] },
    { title: 'Change your theme or sign out', paragraphs: ['Choose Appearance to change the theme for this browser. Wormatia is available under both Light scheme and Dark scheme. Choose Log out to end the current session.'] },
  ],
} satisfies GuideArticle
