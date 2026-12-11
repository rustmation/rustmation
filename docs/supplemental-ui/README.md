# muench.dev Antora theme

Shared supplemental UI for muench.dev Antora documentation, based on the Browser Sync documentation theme. It adds the branded header and footer, light and dark modes, sidebar icons, and styles for documentation content to the Antora Default UI.

## Use in a documentation project

If your playbook is at `docs/antora-playbook.yml`, add this repository from the root of your project:

```sh
git submodule add https://git.muench.dev/muench-dev/antora-supplemental-ui-template.git docs/antora-ui
```

In the playbook, keep your own `site` and `content` settings and point `ui.supplemental_files` at the shared checkout. The path is relative to the playbook:

```yaml
ui:
  bundle:
    url: https://gitlab.com/antora/antora-ui-default/-/jobs/artifacts/HEAD/raw/build/ui-bundle.zip?job=bundle-stable
    snapshot: true
  supplemental_files: ./antora-ui/supplemental-ui
```

Build the site as usual. On a fresh checkout, including CI, initialize the theme first with `git submodule update --init`. The submodule pins the theme to a specific commit; update that reference to adopt later changes.

### Site title and links

The header and footer use `site.title`. The Overview link follows `site.start_page`, and the sidebar comes from the project's Antora navigation files. To add a footer description or shortcuts, merge these optional keys into your existing `site` settings:

```yaml
site:
  keys:
    site-description: 'Installation and reference documentation for Example.'
    quick-start-url: '/example/1.0/quick-start.html'
    api-reference-url: '/example/1.0/api-reference.html'
```

Use the generated page paths with a leading `/` and no hosting prefix. Antora makes them relative to the current page so they work on sites hosted under a subpath. Absolute URLs also work.

### Optional Mermaid diagrams

Install `mermaid` in the npm project that builds your Antora site, then register both extensions in the playbook:

```yaml
antora:
  extensions:
    - ./antora-ui/extensions/mermaid-asset.js
asciidoc:
  extensions:
    - ./antora-ui/extensions/mermaid-block.js
```

Use a `[mermaid]` listing block on a page. Diagrams are rendered with the active light or dark palette:

```asciidoc
.Build flow
[mermaid]
----
flowchart LR
  Source --> Antora --> Site
----
```

## Run QA

On Node.js 24, run `npm ci`, `npx playwright install chromium`, and `npm test`. The test builds an example Antora site with and without Mermaid, then checks the theme in Chromium. Forgejo runs the same test on pushes and pull requests.
