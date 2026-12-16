# syntax=docker/dockerfile:1

FROM --platform=$BUILDPLATFORM tonistiigi/xx:1.6.1 AS xx

FROM --platform=$BUILDPLATFORM node:24-slim AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN npm run build

FROM --platform=$BUILDPLATFORM rust:1-alpine AS rust-builder
COPY --from=xx / /
RUN apk add --no-cache clang lld musl-dev
ARG TARGETPLATFORM
RUN xx-apk add --no-cache musl-dev gcc

WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY --from=web-builder /app/web/dist ./web/dist

RUN set -eu; \
    TARGET_TRIPLE="$(xx-cargo --print-target-triple)"; \
    rustup target add "$TARGET_TRIPLE"; \
    CARGO_PROFILE_RELEASE_STRIP=symbols xx-cargo build --release --locked; \
    mkdir -p /out; \
    cp "target/${TARGET_TRIPLE}/release/canto" /out/canto; \
    xx-verify /out/canto

FROM --platform=$BUILDPLATFORM alpine:3.21 AS singbox-fetcher
ARG TARGETARCH
ARG SING_BOX_VERSION=1.14.9
RUN apk add --no-cache curl tar
RUN set -eu; \
    mkdir -p /out; \
    curl -fsSL "https://github.com/SagerNet/sing-box/releases/download/v${SING_BOX_VERSION}/sing-box-${SING_BOX_VERSION}-linux-${TARGETARCH}-musl.tar.gz" \
      | tar -xzf - -C /tmp; \
    cp "/tmp/sing-box-${SING_BOX_VERSION}-linux-${TARGETARCH}-musl/sing-box" /out/sing-box; \
    chmod +x /out/sing-box

FROM alpine:3.21
RUN apk add --no-cache ca-certificates tzdata \
    && addgroup -g 1000 canto \
    && adduser -D -u 1000 -G canto -h /data canto \
    && mkdir -p /etc/canto /data \
    && chown -R canto:canto /data

COPY --from=rust-builder /out/canto /usr/local/bin/canto
COPY --from=singbox-fetcher /out/sing-box /usr/local/bin/sing-box
COPY docker/canto.toml /etc/canto/canto.toml

USER canto
WORKDIR /data
VOLUME ["/data"]
EXPOSE 5800

ENTRYPOINT ["canto"]
CMD ["run"]
