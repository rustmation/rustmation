#!/usr/bin/env bash
set -euo pipefail

if [[ ${1:-} == --help || ${1:-} == -h ]]; then
  echo "Usage: $0 [email]"
  echo "Reset a password in the local Docker Compose database (default: admin@example.com)."
  exit 0
fi

email=${1-admin@example.com}
if (( $# > 1 )) || [[ $email != *@* ]]; then
  echo "Usage: $0 [email]" >&2
  exit 2
fi
if [[ ! -t 0 ]]; then
  echo "Run this script in a terminal to enter the new password." >&2
  exit 1
fi
for command in docker openssl argon2; do
  if ! command -v "$command" >/dev/null; then
    echo "Missing required command: $command" >&2
    exit 1
  fi
done

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)

IFS= read -rs -p "New password for $email (at least 8 characters): " password
printf '\n' >&2
if (( ${#password} < 8 )); then
  echo "Password is too short." >&2
  exit 1
fi
IFS= read -rs -p 'Confirm new password: ' confirmation
printf '\n' >&2
if [[ $password != "$confirmation" ]]; then
  echo "Passwords do not match." >&2
  exit 1
fi

salt=$(openssl rand -hex 16)
hash=$(printf '%s' "$password" | argon2 "$salt" -id -m 16 -t 3 -p 1 -e)
unset password confirmation

{
  printf '%s\n' "\\set password_hash '$hash'"
  cat <<'SQL'
UPDATE users
SET password_hash = :'password_hash'
WHERE lower(email) = lower(:'email')
RETURNING email AS reset_email
\gset
\echo Password reset for :reset_email
SQL
} | docker compose -f "$root/docker/compose.yml" exec -T postgres \
  sh -c 'exec psql -X -U "$POSTGRES_USER" -d "$POSTGRES_DB" -v ON_ERROR_STOP=1 -v "email=$1"' sh "$email"
