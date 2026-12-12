import type { GuideArticle } from '../topics'

export default {
  intro: 'Read and edit rows in the grid, follow links to other tables, and save filters as views your team can reopen.',
  sections: [
    {
      title: 'Edit a cell',
      id: 'edit',
      steps: [
        'Select a cell to edit it, or focus it with the keyboard and press Enter. Press Enter to save a text edit, Tab to save and move to the next cell, or Escape to cancel.',
        'Use Add row to enter a new record at the end of the grid. If someone else edits the same row, use Reload row before you try again.',
      ],
      figures: [{
        file: 'table-cell.png',
        width: 500,
        height: 115,
        alt: 'Requests table with the first Title cell open as a text field.',
        caption: 'A text cell opens an editor in the grid. Press Enter to save or Escape to cancel.',
      }],
    },
    {
      title: 'Save a filtered view',
      id: 'views',
      steps: [
        'Choose Filters above the grid. Add conditions, then choose All (AND) or Any (OR). Use Add group to combine the two, such as Priority greater than 2 AND (Status starts with open OR Status ends with review).',
        'Choose Apply filters to update the grid from the first page, or Cancel to keep your current results. For a simple filter on one column, use Filter in the column header.',
        'Select Save as view, name the view, and select Save view. Reopen it from the table’s view selector, or choose All rows to return to the unfiltered view.',
      ],
      figures: [{
        file: 'table-view.png',
        width: 575,
        height: 184,
        alt: 'Requests table with one active filter and the Save as view button.',
        caption: 'After you apply a filter, Save as view stores it for later. The table still owns all the rows.',
      }],
    },
    {
      title: 'Manage columns',
      paragraphs: [
        'Tenant administrators can use the plus in the header to add a column. Use Link to table when a field should select a record from another table.',
        'Column types determine the editors and filters available. Editors can save a filtered view for the tenant.',
      ],
    },
  ],
} satisfies GuideArticle
