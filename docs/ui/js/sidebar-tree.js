// Antora handles clicks and the active path. Expose that state to assistive
// technology and let the theme collapse the top-level lists as well.
document.querySelectorAll('.nav-menu .nav-item[data-depth="1"]').forEach((section, index) => {
  const toggle = section.querySelector(':scope > .nav-item-toggle')
  const label = section.querySelector(':scope > .nav-text')
  const list = section.querySelector(':scope > .nav-list')
  if (!toggle || !label || !list) return

  list.id ||= `docs-nav-section-${index + 1}`
  toggle.setAttribute('aria-label', label.textContent.trim())
  toggle.setAttribute('aria-controls', list.id)
  const updateExpanded = () =>
    toggle.setAttribute('aria-expanded', String(section.classList.contains('is-active')))
  updateExpanded()
  new MutationObserver(updateExpanded).observe(section, { attributeFilter: ['class'] })
})
