# syntax=docker/dockerfile:1.7
FROM rust:1.95-bookworm AS builder

ENV RUSTUP_TOOLCHAIN=1.95.0 \
    CARGO_TERM_COLOR=always

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libxkbcommon-dev \
    libwayland-dev \
    libx11-dev \
    libfontconfig1-dev \
    libdbus-1-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --workspace --release --locked && \
    mkdir -p /out && \
    cp target/release/centola \
       target/release/centola-cli \
       /out/

FROM debian:bookworm-slim AS appimage

ARG TARGETARCH

# appimagetool is itself an AppImage, so extract and run it instead of relying
# on FUSE, which is normally unavailable inside Docker.
ENV APPIMAGE_EXTRACT_AND_RUN=1

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    file \
    zlib1g \
    && rm -rf /var/lib/apt/lists/*

RUN case "${TARGETARCH:-amd64}" in \
      amd64) tool_arch=x86_64 ;; \
      arm64) tool_arch=aarch64 ;; \
      *) tool_arch="${TARGETARCH}" ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/appimagetool \
       "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${tool_arch}.AppImage" \
    && chmod 0755 /usr/local/bin/appimagetool

COPY --from=builder /src/Cargo.toml /tmp/Cargo.toml
COPY scripts/make-appimage.sh /opt/build/scripts/make-appimage.sh
COPY packaging/linux /opt/build/packaging/linux
COPY --from=builder /out/centola /opt/appimage/centola

RUN version="$(sed -n 's/^version = "\(.*\)"/\1/p' /tmp/Cargo.toml | head -n1)" \
    && case "${TARGETARCH:-amd64}" in \
         amd64) arch=x86_64 ;; \
         arm64) arch=aarch64 ;; \
         *) arch="${TARGETARCH}" ;; \
       esac \
    && ARCH="$arch" /opt/build/scripts/make-appimage.sh \
         /opt/appimage/centola "/out/centola-${version}-${arch}.AppImage"

FROM scratch AS artifacts
COPY --from=builder /out/ /
COPY --from=appimage /out/ /
