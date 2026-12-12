/** Keep exact package versions in calls and artifacts; shorten whole releases in the UI. */
export function formatPackageVersion(version = ''): string {
  return version.replace(/^(\d+)\.0\.0$/, 'v$1')
}

export function packageContentsLabel(flows: number, entries: number): string {
  return `${flows} ${flows === 1 ? 'flow' : 'flows'}, ${entries} ${entries === 1 ? 'entry point' : 'entry points'}`
}
