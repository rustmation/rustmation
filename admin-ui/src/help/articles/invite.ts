import type { GuideArticle } from '../topics'

export default {
  intro: 'Use the invitation sent by your team administrator to join a tenant.',
  sections: [
    { title: 'Accept your invitation', steps: ['Open the invitation link. If you already have an account, sign in to that account and select Accept invitation.', 'If you are new to this installation, enter your display name and a password, then select Accept invitation.'] },
    { title: 'If the link fails', paragraphs: ['Check that you opened the full invitation link. If it is expired or has already been used, contact the team administrator for help or a fresh invitation.'] },
  ],
} satisfies GuideArticle
