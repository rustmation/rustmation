import type { GuideArticle } from '../topics'

export default {
  intro: 'Browse tenant tables that you can use both in the Admin UI and from an Internal Table node in a workflow.',
  sections: [
    { title: 'Open or create a table', steps: ['Select the name of an existing table to open its rows and columns.', 'If you can manage tables, choose New table, enter a name, and choose Save. Open the table and add a column for each kind of data you want to store.'] },
    { title: 'Choose column types', paragraphs: ['Choose a type that fits the value, such as Short text for a name, Whole number for a count, or Link to table for a relationship. A typed column lets both the grid and workflows validate the value.'] },
  ],
} satisfies GuideArticle
