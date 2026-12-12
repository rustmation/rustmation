import type { GuideArticle } from '../topics'

export default {
  intro: 'Build workflows by connecting nodes on the canvas. Test the current draft, inspect its data, and publish a version when it is ready for production.',
  sections: [
    {
      title: 'Configure a node',
      id: 'configure',
      steps: [
        'Use the plus after an existing node to insert a connected step, or add a node from the palette and connect the handles yourself.',
        'Select a node on the canvas. Use Parameters to set its inputs. Where a field offers an Expression mode, switch to it to use incoming data or values from earlier nodes.',
      ],
      figures: [{
        file: 'flow-parameters.png',
        width: 420,
        height: 465,
        alt: 'Limit node with Parameters selected and Maximum items set to 1.',
        caption: 'Parameters contains the settings for the selected node. Limit keeps up to the number of items you enter.',
      }],
    },
    {
      title: 'Filter rows in an Internal Table node',
      id: 'internal-table-filters',
      steps: [
        'In the Internal Table node’s Parameters, choose List rows and select a table. Under Row filters, choose All (AND) to require every condition or Any (OR) to require at least one.',
        'To find requests with priority above 2 that are open or awaiting review, keep All (AND) at the top. Add a Priority condition with Greater than and 2, then choose Add group and set that group to Any (OR).',
        'In the group, add two conditions on Status: Starts with open and Ends with review. These operators ignore case and match the text you enter literally. Use Expression next to a value to read it from the workflow input.',
        'Execute the workflow and open the node’s Output to check the matching rows. If a column is unavailable, choose another column or remove its condition before running again.',
      ],
    },
    {
      title: 'Combine conditions in If, Filter, or Switch',
      id: 'workflow-conditions',
      steps: [
        'In If or Filter, open Conditions. In Switch, add a routing rule first. Use Add condition to compare a left value and, where needed, a right value. Switch either value to Expression to read from the current item.',
        'Choose All (AND) to require every condition or Any (OR) to require at least one. Use Add group when part of the rule needs different logic. For example, put Status is equal to open and Status is equal to review in an Any group inside an All group that also requires Priority > 2.',
        'Test the node and check its outputs. If routes to true or false. Filter keeps matching items. Switch applies its First matching rule or All matching rules setting and can send unmatched items to Fallback.',
      ],
    },
    {
      title: 'Filter rows in PostgreSQL, MariaDB, or MySQL',
      id: 'database-filters',
      steps: [
        'Choose Select Rows, then browse or enter the schema or database and the table or view.',
        'Under Filters, choose Add condition, then open Select column to pick a column from the list. If the catalog is unavailable, choose Enter column name manually. Type a plain text value without surrounding quotes, or switch to Expression. Use In list with a JSON array, or Is null without a value.',
        'Use Add group to combine All (AND) and Any (OR). The database applies these filters before sorting and pagination. If you choose Run SQL, put the filter in your SQL statement’s WHERE clause instead.',
      ],
    },
    {
      title: 'Test a draft and inspect output',
      id: 'test',
      steps: [
        'For your first test, connect Start to a Limit node and set Maximum items to 1.',
        'Use Run input to enter a sample JSON item such as {"order":"A-104","status":"ready"}, then choose Execute. This runs the current canvas, including unsaved edits.',
        'When execution finishes, select Limit on the canvas and open Output. Use the Input pane or tab to see what reached the node.',
      ],
      figures: [{
        file: 'flow-output.png',
        width: 420,
        height: 350,
        alt: 'Limit node Output tab showing one item in the table.',
        caption: 'Output shows the items the selected node returned in this run.',
      }],
    },
    {
      title: 'Debug an execution',
      id: 'debug',
      paragraphs: [
        'Use Debug for execution status and trace details. If a node fails, Show node opens the failed step. In Executions, select a past run to inspect its retained data without rerunning the flow.',
        'Use a breakpoint for an interactive run or Test this node in the node panel when you only need to check one step. Use the assistant for drafts and debugging when it is configured for your tenant.',
      ],
    },
    {
      title: 'Save, publish, and activate',
      id: 'publish',
      paragraphs: [
        'Save draft stores your edits. Publish creates a production version from the saved draft. Turn on Active when published triggers should accept production events.',
        'Select a trigger node to edit its settings and see any available test controls. Automatic triggers use the published configuration until you publish again.',
      ],
    },
  ],
} satisfies GuideArticle
