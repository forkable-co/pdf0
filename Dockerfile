# syntax=docker/dockerfile:1
# pdf0 — self-contained server image.
# Multi-stage: build the SPA, then compile the server, then ship a slim runtime
# with the binary + the built SPA. The server serves the SPA from WEB_DIST at
# runtime (it is not embedded).

# --- Stage 1: build the web SPA --------------------------------------------------
FROM node:22-bookworm AS web
WORKDIR /src
ENV PNPM_HOME=/pnpm PATH=/pnpm:$PATH
RUN corepack enable && corepack prepare pnpm@10 --activate \
 && apt-get update && apt-get install -y --no-install-recommends git ca-certificates \
 && rm -rf /var/lib/apt/lists/*
# Whole context so gen:api:check can read ../openapi.json. .dockerignore keeps
# target/, node_modules/ and dist/ out.
COPY . .
WORKDIR /src/web
# Embed the shared 0-i18n catalogs at the pinned rev (.0-i18n-ref). Without a
# 0-i18n checkout the SPA builds English-only; I18N_STRICT makes that a hard
# error so a release image can never silently ship without translations.
RUN git clone --quiet https://github.com/forkable-co/0-i18n /0-i18n \
 && git -C /0-i18n checkout --quiet "$(cat .0-i18n-ref)"
ENV ZERO_I18N_DIR=/0-i18n I18N_STRICT=1
RUN pnpm install --frozen-lockfile && pnpm build

# --- Stage 2: build the server ---------------------------------------------------
FROM rust:1-bookworm AS build
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release -p pdf0-server

# --- Stage 3: runtime ------------------------------------------------------------
FROM debian:bookworm-slim
# tesseract-ocr (+ English data) is the bundled OCR engine: Apache-2.0, so it ships
# in the image, and OCR works out of the box for a self-hoster — no model files to
# provision (see /v1/capabilities, config.rs). Add more languages with the matching
# tesseract-ocr-<lang> packages. A higher-quality in-process engine (ocrs) is opt-in
# via PDFCRAFT_MODELS; pdf0 ships no ocrs models (they are CC-BY-SA, off our
# licence allow-list).
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tesseract-ocr tesseract-ocr-eng \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 pdf0
COPY --from=build /src/target/release/pdf0-server /usr/local/bin/pdf0-server
COPY --from=web   /src/web/dist /app/web/dist
USER pdf0
EXPOSE 8099
# DATABASE_URL has no default (a secret; naming.md §8) — provide it at runtime,
# pointed at the NOSUPERUSER app role so RLS is enforced.
ENV BIND_ADDR=0.0.0.0:8099 \
    WEB_DIST=/app/web/dist \
    MAX_CONNECTIONS=10
ENTRYPOINT ["pdf0-server"]
