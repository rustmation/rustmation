(() => {
  const STORAGE_KEY = 'muench-docs-theme';
  let mermaidRenderGeneration = 0;

  function getMermaidConfig(theme) {
    const isDark = theme === 'dark';
    return {
      startOnLoad: false,
      securityLevel: 'strict',
      theme: 'base',
      flowchart: {
        useMaxWidth: true,
        htmlLabels: true,
        curve: 'basis',
        nodeSpacing: 36,
        rankSpacing: 44,
        padding: 14,
      },
      sequence: {
        useMaxWidth: true,
        diagramMarginX: 20,
        diagramMarginY: 14,
        actorMargin: 42,
        boxMargin: 10,
        messageMargin: 34,
        mirrorActors: false,
        bottomMarginAdj: 2,
      },
      themeVariables: isDark
        ? {
            darkMode: true,
            background: 'transparent',
            fontFamily:
              'InterVariable, Inter, ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
            fontSize: '14px',
            primaryColor: '#0c4a6e',
            primaryTextColor: '#f0f9ff',
            primaryBorderColor: '#38bdf8',
            secondaryColor: '#065f46',
            secondaryTextColor: '#ecfdf5',
            secondaryBorderColor: '#19df92',
            tertiaryColor: '#312e81',
            tertiaryTextColor: '#eef2ff',
            tertiaryBorderColor: '#818cf8',
            lineColor: '#38bdf8',
            textColor: '#e2edf5',
            mainBkg: '#0b2133',
            clusterBkg: 'rgba(25, 223, 146, 0.06)',
            clusterBorder: '#22d3a8',
            titleColor: '#bfe7ff',
            edgeLabelBackground: '#0a1d2e',
            actorBkg: '#0b4f8c',
            actorBorder: '#19df92',
            actorTextColor: '#ffffff',
            actorLineColor: '#38bdf8',
            signalColor: '#e2edf5',
            signalTextColor: '#e2edf5',
            labelBoxBkgColor: '#103554',
            labelBoxBorderColor: '#38bdf8',
            labelTextColor: '#e0f2fe',
            loopTextColor: '#bfe7ff',
            noteBkgColor: '#451a03',
            noteBorderColor: '#f59e0b',
            noteTextColor: '#fef3c7',
            activationBkgColor: '#115e59',
            activationBorderColor: '#19df92',
          }
        : {
            darkMode: false,
            background: 'transparent',
            fontFamily:
              'InterVariable, Inter, ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
            fontSize: '14px',
            primaryColor: '#e0f2fe',
            primaryTextColor: '#0f172a',
            primaryBorderColor: '#0284c7',
            secondaryColor: '#d1fae5',
            secondaryTextColor: '#064e3b',
            secondaryBorderColor: '#059669',
            tertiaryColor: '#e0e7ff',
            tertiaryTextColor: '#1e1b4b',
            tertiaryBorderColor: '#4f46e5',
            lineColor: '#166678',
            textColor: '#0f172a',
            mainBkg: '#f8fcfd',
            clusterBkg: 'rgba(22, 102, 120, 0.055)',
            clusterBorder: '#166678',
            titleColor: '#005197',
            edgeLabelBackground: '#f8fcfd',
            actorBkg: '#0b4f8c',
            actorBorder: '#19df92',
            actorTextColor: '#ffffff',
            actorLineColor: '#166678',
            signalColor: '#0f172a',
            signalTextColor: '#0f172a',
            labelBoxBkgColor: '#e0f2fe',
            labelBoxBorderColor: '#0284c7',
            labelTextColor: '#0c4a6e',
            loopTextColor: '#005197',
            noteBkgColor: '#fef3c7',
            noteBorderColor: '#d97706',
            noteTextColor: '#78350f',
            activationBkgColor: '#ccfbf1',
            activationBorderColor: '#0f766e',
          },
    };
  }

  async function renderMermaidDiagrams(theme) {
    if (!window.mermaid) return;
    const canvases = document.querySelectorAll('.mermaid-diagram-canvas');
    if (!canvases.length) return;

    const generation = ++mermaidRenderGeneration;
    window.mermaid.initialize(getMermaidConfig(theme));

    for (let i = 0; i < canvases.length; i += 1) {
      if (generation !== mermaidRenderGeneration) return;
      const canvas = canvases[i];
      let source = canvas.dataset.mermaidSource;
      if (!source) {
        const pre = canvas.querySelector('pre.mermaid');
        if (!pre) continue;
        source = (pre.textContent || '').trim();
        canvas.dataset.mermaidSource = source;
      }
      if (!source) continue;

      try {
        const renderId = `muench-mermaid-${generation}-${i}`;
        const result = await window.mermaid.render(renderId, source);
        if (generation !== mermaidRenderGeneration) return;
        canvas.innerHTML = result.svg;
        canvas.classList.add('is-rendered');
        if (typeof result.bindFunctions === 'function') {
          result.bindFunctions(canvas);
        }
      } catch (err) {
        console.error('Mermaid render failed:', err);
      }
    }
  }

  function applyTheme(theme) {
    document.documentElement.setAttribute('data-theme', theme);
    if (document.body) {
      document.body.setAttribute('data-theme', theme);
    }
    const btn = document.getElementById('muench-theme-toggle');
    if (btn) {
      const next = theme === 'dark' ? 'light' : 'dark';
      btn.setAttribute('aria-label', `Switch to ${next} theme`);
      btn.setAttribute('title', `Switch to ${next} theme`);
    }
    renderMermaidDiagrams(theme);
  }

  function resolveInitialTheme() {
    try {
      const saved = localStorage.getItem(STORAGE_KEY);
      if (saved === 'dark' || saved === 'light') return saved;
    } catch (_) {}
    return window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches
      ? 'dark'
      : 'light';
  }

  const current = resolveInitialTheme();
  applyTheme(current);

  const toggleBtn = document.getElementById('muench-theme-toggle');
  if (toggleBtn) {
    toggleBtn.addEventListener('click', () => {
      const active = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';
      const next = active === 'dark' ? 'light' : 'dark';
      try {
        localStorage.setItem(STORAGE_KEY, next);
      } catch (_) {}
      applyTheme(next);
    });
  }

  if (window.matchMedia) {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    mq.addEventListener('change', (ev) => {
      try {
        if (localStorage.getItem(STORAGE_KEY)) return;
      } catch (_) {}
      applyTheme(ev.matches ? 'dark' : 'light');
    });
  }
})();
