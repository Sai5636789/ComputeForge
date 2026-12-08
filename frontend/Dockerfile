# syntax=docker/dockerfile:1
# Multi-stage build for the Next.js frontend.
# Node 24, multi-arch (ARM64 on the Mac).
FROM node:24-alpine AS deps
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund

FROM node:24-alpine AS builder
WORKDIR /app
COPY --from=deps /app/node_modules ./node_modules
COPY . ./
# NEXT_PUBLIC_* values are baked in at build time.
ARG NEXT_PUBLIC_API_URL=http://127.0.0.1:8000
ARG NEXT_PUBLIC_TELEMETRY_URL=http://127.0.0.1:5000
ENV NEXT_PUBLIC_API_URL=$NEXT_PUBLIC_API_URL \
    NEXT_PUBLIC_TELEMETRY_URL=$NEXT_PUBLIC_TELEMETRY_URL \
    NEXT_TELEMETRY_DISABLED=1
RUN npm run build

FROM node:24-alpine AS runner
WORKDIR /app
ENV NODE_ENV=production \
    NEXT_TELEMETRY_DISABLED=1
RUN addgroup -S computeforge && adduser -S computeforge -G computeforge
COPY --from=builder /app/public ./public
COPY --from=builder --chown=computeforge:computeforge /app/.next/standalone ./
COPY --from=builder --chown=computeforge:computeforge /app/.next/static ./.next/static
USER computeforge
EXPOSE 3000
ENV PORT=3000 HOSTNAME="0.0.0.0"
CMD ["node", "server.js"]
