#!/usr/bin/env bash
set -euo pipefail

cargo build --locked -p rustmation-server --bin rustmation-server
server="$(pwd)/${CARGO_TARGET_DIR:-target}/debug/rustmation-server"
if [[ ${CARGO_TARGET_DIR:-} = /* ]]; then
  server="$CARGO_TARGET_DIR/debug/rustmation-server"
fi

runtime="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/rustmation-e2e.XXXXXX")"
postgres=
cleanup() {
  if [[ -n $postgres ]]; then
    docker rm -f -v "$postgres" >/dev/null
  fi
  rm -rf -- "$runtime"
}
trap cleanup EXIT

pnpm -C admin-ui exec vite build --outDir "$runtime/ui" --emptyOutDir --logLevel warn
postgres="$(docker run --detach --rm --publish 127.0.0.1::5432 \
  -e POSTGRES_USER=rustmation -e POSTGRES_PASSWORD=rustmation -e POSTGRES_DB=rustmation \
  postgres:18-alpine)"
deadline=$((SECONDS + 60))
until docker exec "$postgres" pg_isready -h 127.0.0.1 -U rustmation -d rustmation >/dev/null; do
  if ((SECONDS >= deadline)); then
    docker logs "$postgres" >&2
    exit 1
  fi
  sleep 1
done
address="$(docker port "$postgres" 5432/tcp)"

E2E_DATABASE_URL="postgres://rustmation:rustmation@$address/rustmation" \
  E2E_RUNTIME="$runtime" E2E_SERVER="$server" \
  pnpm -C admin-ui exec playwright test "$@"
