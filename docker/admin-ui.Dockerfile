# Static Admin UI served by nginx, which also proxies gRPC-Web to the server.
FROM node:24-slim AS build
WORKDIR /src
RUN corepack enable
COPY package.json pnpm-workspace.yaml pnpm-lock.yaml ./
COPY admin-ui/package.json admin-ui/
COPY docs/package.json docs/
RUN pnpm install --frozen-lockfile --filter @rustmation/admin-ui
COPY admin-ui admin-ui
RUN pnpm -C admin-ui build

FROM nginx:1-alpine
ENV RUSTMATION_API_UPSTREAM=server:8080
COPY docker/nginx.conf /etc/nginx/templates/default.conf.template
COPY --from=build /src/admin-ui/dist /usr/share/nginx/html
