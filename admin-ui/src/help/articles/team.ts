import type { GuideArticle } from '../topics'

export default {
  intro: 'Tenant administrators can manage who can access the active tenant and what each member can do.',
  sections: [
    {
      title: 'Invite a member',
      steps: [
        'Enter the address in Invite by email and choose a Role.',
        'Select Create invite and share the invitation link with that person. The link expires in seven days. They can accept it with an existing account or set up a new one.',
      ],
    },
    {
      title: 'Manage existing access',
      paragraphs: [
        'Review the members and their roles. Use the available controls to change someone’s access or remove membership. Changing the tenant’s sign-in policy requires the owner role.',
      ],
    },
  ],
} satisfies GuideArticle
