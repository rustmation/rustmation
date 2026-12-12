import type { GuideArticle } from '../topics'

export default {
  intro: 'Tenant administrators can expose selected published workflows as tools for MCP clients and control which clients can use them.',
  sections: [
    {
      title: 'Publish an endpoint',
      steps: [
        'Choose New endpoint, set a name, and add the tool definitions clients should see.',
        'For each tool, select an active Published flow, the trigger and result node, and the result port. The tool uses the selected published version.',
        'Review the input schema, the workflow’s effects, and the selected output before you choose Publish endpoint.',
      ],
    },
    {
      title: 'Give a client access',
      paragraphs: [
        'Open the endpoint and manage its client tokens. Use Copy URL for the endpoint address. A token can call all published tools on that endpoint. Revoke the token when its client no longer needs access.',
      ],
    },
  ],
} satisfies GuideArticle
