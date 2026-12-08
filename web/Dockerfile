# rainbird-web: the dashboard, as its own image. Built from web/ by CI and
# published to Docker Hub as peavers/rainbird-web.
#
# No .npmrc: every package is public, so the build needs no secret at all.
FROM node:22-bookworm-slim AS builder
WORKDIR /app
COPY package*.json ./
RUN npm ci --no-audit --no-fund
COPY . .
RUN npm run build

# nginx as uid 101, listening on 8080, writing only under /tmp and
# /var/cache/nginx. It includes /etc/nginx/conf.d/*.conf; the .inc files are
# included by name from default.conf.
FROM nginxinc/nginx-unprivileged:1.29-alpine
COPY --from=builder /app/dist /usr/share/nginx/html
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY proxy-headers.inc security-headers.inc /etc/nginx/conf.d/
EXPOSE 8080
