// Fails if a production dependency of the Admin UI is not under an allowed
// (OSI-approved) license. Usage: pnpm licenses list --prod --json | node scripts/check-licenses.mjs
const ALLOWED = new Set([
  '0BSD', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'BlueOak-1.0.0', 'ISC', 'MIT', 'MPL-2.0',
  '(Apache-2.0 AND BSD-3-Clause)',
])

let input = ''
for await (const chunk of process.stdin) input += chunk
const byLicense = JSON.parse(input)
const bad = Object.entries(byLicense).filter(([license]) => !ALLOWED.has(license))
for (const [license, pkgs] of bad) {
  console.error(`not allowed: ${license}: ${pkgs.map((p) => p.name).join(', ')}`)
}
const total = Object.values(byLicense).reduce((n, pkgs) => n + pkgs.length, 0)
console.log(`${total} production packages checked, ${bad.length} disallowed license(s)`)
process.exit(bad.length ? 1 : 0)
