'use strict'

const fs = require('node:fs')
const path = require('node:path').posix

module.exports.register = function () {
  this.on('playbookBuilt', ({ playbook }) => {
    playbook.site.keys = { ...playbook.site.keys, muenchMermaid: true }
  })

  this.on('uiLoaded', ({ playbook, uiCatalog }) => {
    const relPath = 'js/vendor/mermaid.min.js'
    if (uiCatalog.findByType('asset').some((file) => file.path === relPath)) {
      return
    }
    const mermaidPath = require.resolve('mermaid/dist/mermaid.min.js', { paths: [playbook.dir] })
    const contents = fs.readFileSync(mermaidPath)
    const stat = fs.statSync(mermaidPath)
    const outPath = path.join(playbook.ui.outputDir, relPath).replace(/^\//, '')
    uiCatalog.addFile({
      contents,
      path: relPath,
      stat,
      type: 'asset',
      out: {
        dirname: path.dirname(outPath),
        basename: path.basename(outPath),
        path: outPath,
      },
    })
  })
}
