'use strict'

function escapeHtml(str) {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
}

function register(registry) {
  registry.block('mermaid', function () {
    const self = this
    self.onContext(['listing', 'literal'])
    self.positionalAttributes(['target', 'format'])
    self.process(function (parent, reader, attrs) {
      const source = reader.getLines().join('\n')
      const title = attrs.title
      const titleHtml = title
        ? `<div class="mermaid-diagram-title">${escapeHtml(title)}</div>`
        : ''
      const html = [
        '<div class="mermaid-diagram">',
        titleHtml,
        '<div class="mermaid-diagram-canvas">',
        `<pre class="mermaid">${escapeHtml(source)}</pre>`,
        '</div>',
        '</div>',
      ]
        .filter(Boolean)
        .join('\n')
      return self.createBlock(parent, 'pass', html, attrs)
    })
  })
}

module.exports.register = register
