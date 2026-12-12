import type { GuideArticle } from '../topics'

export default {
  intro: 'Install and manage versioned WASM packages that add node types to the current tenant.',
  sections: [
    { title: 'Install a package', steps: ['Choose Upload package and select the .wormation-plugin bundle. Existing .rmplugin bundles also work.', 'Open Manage capabilities on the uploaded version. Review its requested permissions, select what it needs, and enable the version.'] },
    { title: 'Manage an installed version', paragraphs: ['Open Manage capabilities to update permissions or disable the version. Remove is available for disabled versions. Check any workflows that use the version before disabling or removing it.'] },
  ],
} satisfies GuideArticle
