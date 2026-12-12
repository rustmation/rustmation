import type { GuideArticle } from '../topics'

export default {
  intro: 'Select Help on any Admin UI page to see what you can do there. The guide opens over your current page, so you can close it and continue where you left off.',
  sections: [
    { title: 'Find a topic', paragraphs: ['Choose a topic in Guide contents. It follows the sections you see in the Admin UI. Detail pages, such as the flow editor, sit under their parent page.'] },
    { title: 'Share an article', paragraphs: ['Open Article permalink at the end of the topic and copy the address. It links to the help article, without including the flow, table, or account you were viewing.'] },
  ],
} satisfies GuideArticle
