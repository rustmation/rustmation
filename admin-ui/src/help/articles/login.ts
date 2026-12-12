import type { GuideArticle } from '../topics'

export default {
  intro: 'Sign in to your Wormation account to open the Admin UI.',
  sections: [
    { title: 'Choose how to sign in', steps: ['For a local account, enter your email and password and select Sign in.', 'If your organization’s sign-in provider is listed, use its button and follow the prompts. You return to the page you requested after successful sign-in.'] },
    { title: 'If you cannot sign in', paragraphs: ['Check that you are using the right account and sign-in method for this installation. Ask a team administrator to check your access, or open the invitation link they sent you if you have not joined yet.'] },
  ],
} satisfies GuideArticle
