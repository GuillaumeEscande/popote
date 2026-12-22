# syntax=docker/dockerfile:1
# Image de l'API : un binaire statique, sans shell ni système.
#   docker build -t popote-api .

ARG RUST_VERSION=1.100

# L'application web : des fichiers statiques, identiques sur toute architecture.
FROM --platform=$BUILDPLATFORM node:26-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web/ ./
RUN npx vue-tsc --noEmit && npx vite build

FROM rust:${RUST_VERSION}-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p popote-api \
 && cp target/release/popote-api /popote-api \
 && mkdir /empty

FROM scratch
COPY --from=build /popote-api /popote-api
COPY --from=web /web/dist /web
# Point de montage du volume, lisible par l'utilisateur de l'image.
COPY --from=build --chown=65534:65534 /empty /data
USER 65534:65534
ENV POPOTE_DB=/data/popote.db \
    POPOTE_LISTEN=0.0.0.0:8080 \
    POPOTE_WEB=/web \
    RUST_LOG=info
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/popote-api", "--healthcheck"]
ENTRYPOINT ["/popote-api"]
LABEL org.opencontainers.image.source="https://github.com/GuillaumeEscande/popote" \
      org.opencontainers.image.description="API web de Popote" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0"
