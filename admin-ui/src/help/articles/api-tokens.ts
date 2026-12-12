import type { GuideArticle } from '../topics'

export default {
  intro: 'Create narrowly scoped tokens for supported clients that need to act in the current tenant.',
  sections: [
    { title: 'Create and use a token', steps: ['Select Create token. Give it a name that identifies the client and select only the scopes required for its tasks.', 'Use Copy token when the secret is shown. Store it in the client’s secret settings; this page does not show the secret again.'] },
    { title: 'Revoke unused access', paragraphs: ['Find the token by name and select its revoke action. Clients using a revoked token must use a replacement before they can connect again.'] },
  ],
} satisfies GuideArticle
