import type { GuideArticle } from '../topics'

export default {
  intro: 'Manage non-secret values that flows can reference by name in a selected tenant environment.',
  sections: [
    { title: 'Set a value for an environment', steps: ['Select the environment you want to edit. Add a variable or open an existing one.', 'Enter a name and a JSON value, then save. Use a reference such as $vars.base_url in an expression in a flow for that environment.'] },
    { title: 'Keep settings separate from secrets', paragraphs: ['Changes apply to future runs. The same variable name can have different values in different environments. Use Credentials for passwords, tokens, and other secrets.'] },
  ],
} satisfies GuideArticle
