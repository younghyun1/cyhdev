# syntax=docker/dockerfile:1

ARG APP_NAME=rust-be-template
# Keep local cache keys stable until these reviewed builder revisions are
# intentionally advanced. The tags retain their human-readable provenance.
ARG RUST_DOCKER_TAG=nightly@sha256:dfd905886275b22be070dad4e8f2c2264bae8341ba7a4b2ceea370249190b044
ARG RUST_ALPINE_DOCKER_TAG=nightly-alpine@sha256:ad0a86a1629fcf9e77b8b6d92a7803e16ce011a1c80a9602786abd5cb225d615
ARG NODE_DOCKER_TAG=26-alpine@sha256:c6ad9e9c1d80f6eb607c26b4b0a132ff7a2344fad1c78ea3baa2a7d4c8de6d94
ARG ALPINE_DOCKER_TAG=3.23@sha256:85fe1e81d6758c208f3e1eed4338a1997e19d4be002d4dd32d3100c9a8c010a0

# Build the pinned EU5 source revision as a browser-native ES module package.
# wasm-pack would otherwise download wasm-bindgen and binaryen release archives
# with no integrity check. wasm-bindgen is built from crates.io, whose index
# checksums cover every locked crate, and wasm-opt comes from Alpine's signed
# binaryen package. `--mode no-install` makes wasm-pack use those PATH binaries:
# it fails when the locked wasm-bindgen version is absent, and it would skip
# wasm-opt silently, so the build step checks both first.
FROM rustlang/rust:${RUST_ALPINE_DOCKER_TAG} AS eu5-wasm
RUN apk add --no-cache binaryen clang lld musl-dev git ca-certificates make perl
# Both tools are compiled by the image's own pinned nightly, above the build
# toolchain argument: what they emit does not depend on the compiler that built
# them, so a newly published nightly reuses these layers instead of recompiling
# two tool crates from source.
ARG WASM_PACK_VERSION=0.15.0
RUN cargo install wasm-pack --version "$WASM_PACK_VERSION" --locked
# Must equal the wasm-bindgen version in vendor/eu5-location-filter/Cargo.lock;
# the build step rejects a mismatch after the submodule moves.
ARG WASM_BINDGEN_VERSION=0.2.127
RUN cargo install wasm-bindgen-cli --version "$WASM_BINDGEN_VERSION" --locked
ARG CYHDEV_BUILD_TOOLCHAIN=${RUST_VERSION}
ENV RUSTUP_TOOLCHAIN="${CYHDEV_BUILD_TOOLCHAIN}"
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --target wasm32-unknown-unknown
WORKDIR /workspace/vendor/eu5-location-filter
COPY vendor/eu5-location-filter/ ./
RUN --mount=type=cache,id=cyhdev-eu5-target,target=/workspace/vendor/eu5-location-filter/target,sharing=locked \
    --mount=type=cache,id=cyhdev-eu5-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=cyhdev-eu5-cargo-git,target=/usr/local/cargo/git/db,sharing=locked \
    locked_bindgen="$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' Cargo.lock)" \
    && if [ "$locked_bindgen" != "$WASM_BINDGEN_VERSION" ]; then \
        echo "EU5 Cargo.lock requires wasm-bindgen ${locked_bindgen:-<missing>}; set WASM_BINDGEN_VERSION to match" >&2; \
        exit 1; \
    fi \
    && wasm-bindgen --version \
    && wasm-opt --version \
    && wasm-pack build --release --mode no-install --target web --no-pack --no-typescript -- \
        --locked --no-default-features --features web \
    && test -s pkg/eu5_location_filter.js \
    && test "$(od -An -tx1 -N4 pkg/eu5_location_filter_bg.wasm | tr -d ' \n')" = "0061736d"

# Collect the lazily fetched language packs and script fonts into one directory
# that mirrors the frame's layout. Exactly one pack per language, all from the
# same build and starting with the zstd frame magic (the pack header sits inside
# the frame), and every font present and shaped like a font file: a missing or
# stale file would otherwise only fail in a visitor's browser. Other files in
# assets/lang and assets/fonts (including the embedded Plex faces) stay behind.
RUN set -eu; \
    mkdir -p /eu5-assets/lang /eu5-assets/fonts; \
    build_ids=""; \
    for code in fr de es pt-br pl ru tr ja ko zh-hans; do \
        matches="$(find assets/lang -maxdepth 1 -type f -name "${code}.*.bitcode.zst" | grep -E "^assets/lang/${code}\.[0-9]{1,20}\.bitcode\.zst$" || true)"; \
        if [ "$(printf '%s\n' "$matches" | grep -c .)" -ne 1 ]; then \
            echo "assets/lang must hold exactly one ${code}.<build>.bitcode.zst" >&2; exit 1; \
        fi; \
        test -s "$matches"; \
        test "$(od -An -tx1 -N4 "$matches" | tr -d ' \n')" = "28b52ffd"; \
        build_ids="$build_ids $(basename "$matches" | cut -d. -f2)"; \
        cp "$matches" /eu5-assets/lang/; \
    done; \
    if [ "$(printf '%s\n' $build_ids | sort -u | wc -l)" -ne 1 ]; then \
        echo "language packs come from different builds:$build_ids" >&2; exit 1; \
    fi; \
    for font in plex-sans-kr plex-sans-jp sans-sc sans-tc noto-sans-arabic noto-sans-devanagari noto-sans-bengali noto-sans-telugu; do \
        test -s "assets/fonts/${font}.ttf"; \
        magic="$(od -An -tx1 -N4 "assets/fonts/${font}.ttf" | tr -d ' \n')"; \
        case "$magic" in 00010000|74727565|4f54544f) ;; *) echo "${font}.ttf is not a font file" >&2; exit 1 ;; esac; \
        cp "assets/fonts/${font}.ttf" /eu5-assets/fonts/; \
    done

# Build the frontend from the committed npm lockfile inside the image build.
# This prevents an ambient local dist directory from changing the backend image.
FROM node:${NODE_DOCKER_TAG} AS frontend-source
WORKDIR /workspace/solid-csr-spa-template
RUN apk add --no-cache gzip zstd
COPY solid-csr-spa-template/package.json solid-csr-spa-template/package-lock.json ./
RUN --mount=type=cache,id=cyhdev-npm-cache,target=/root/.npm,sharing=locked \
    npm ci --strict-peer-deps --no-audit --no-fund
COPY solid-csr-spa-template/ ./
# Browser locale chunks import these public catalogs from the backend-owned source.
COPY rust-be-template/i18n/ui/ /workspace/rust-be-template/i18n/ui/

# Keep source-only frontend checks independent of the optimized EU5 build.
FROM frontend-source AS frontend
COPY --from=eu5-wasm /workspace/vendor/eu5-location-filter/web/index.html ./public/eu5-locations-db/app/index.html
COPY --from=eu5-wasm /workspace/vendor/eu5-location-filter/pkg/eu5_location_filter.js ./public/eu5-locations-db/app/pkg/eu5_location_filter.js
COPY --from=eu5-wasm /workspace/vendor/eu5-location-filter/pkg/eu5_location_filter_bg.wasm ./public/eu5-locations-db/app/pkg/eu5_location_filter_bg.wasm
COPY --from=eu5-wasm /eu5-assets/ ./public/eu5-locations-db/app/
ARG APP_BUILD_EPOCH
ARG SOURCE_DATE_EPOCH
# The EU5 app is served gzip-only, so the zstd pass skips it: its WebAssembly
# module and fonts are the largest inputs to the slowest compressor setting,
# and the cleanup below would delete that output again.
RUN npm run build \
    && find ./dist -type f ! -iname '*.png' ! -iname '*.jpg' ! -iname '*.gz' ! -iname '*.zst' \
        -exec sh -c 'gzip -9 -c "$1" > "$1.gz"' _ {} \; \
    && find ./dist -type f ! -path './dist/eu5-locations-db/app/*' ! -iname '*.png' ! -iname '*.jpg' ! -iname '*.gz' ! -iname '*.zst' \
        -exec sh -c 'zstd --ultra -22 -q -c "$1" > "$1.zst"' _ {} \; \
    && find ./dist/eu5-locations-db/app -type f ! -name '*.gz' ! -path './dist/eu5-locations-db/app/lang/*.bitcode.zst' -delete \
    && test -z "$(find ./dist/eu5-locations-db/app -type f ! -name '*.gz' ! -path './dist/eu5-locations-db/app/lang/*.bitcode.zst' -print -quit)" \
    && find ./dist/eu5-locations-db/app -type f -name '*.gz' -exec gzip -t {} + \
    && test "$(find ./dist/eu5-locations-db/app/lang -type f -name '*.bitcode.zst' | wc -l)" -eq 10 \
    && test "$(find ./dist/eu5-locations-db/app/fonts -type f -name '*.ttf.gz' | wc -l)" -eq 8

# The compatibility artifact preserves the original build.sh ABI and output:
# glibc, Zen 3 tuning, no UPX, and a host-visible Cargo release path.
FROM rustlang/rust:${RUST_DOCKER_TAG} AS host-release
ARG APP_NAME
# Pumpkin's generated biome tree needs more compiler stack than the musl default.
ENV RUST_MIN_STACK=33554432
ARG RUST_TARGET=x86_64-unknown-linux-gnu
ARG RUST_TARGET_CPU=znver3
WORKDIR /workspace
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates clang git gzip libpq-dev libzstd-dev lld make perl pkg-config zstd \
    && rm -rf /var/lib/apt/lists/*
ARG CYHDEV_BUILD_TOOLCHAIN=${RUST_VERSION}
ENV RUSTUP_TOOLCHAIN="${CYHDEV_BUILD_TOOLCHAIN}"
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
COPY . ./
COPY --from=frontend /workspace/solid-csr-spa-template/dist/ solid-csr-spa-template/dist/
ARG APP_BUILD_EPOCH
ARG SOURCE_DATE_EPOCH
RUN --mount=type=cache,target=/workspace/target/,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git/db,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/registry/,sharing=locked \
    build_epoch="${APP_BUILD_EPOCH:-${SOURCE_DATE_EPOCH:-$(date +%s)}}" \
    && RUSTFLAGS="-C target-cpu=${RUST_TARGET_CPU}" \
    CFLAGS="-march=${RUST_TARGET_CPU} -O3" \
    APP_BUILD_EPOCH="$build_epoch" \
    cargo build --locked --release --package "$APP_NAME" --package minecraft-seed --target "$RUST_TARGET" \
        -Z build-std=core,alloc,std,panic_unwind \
        -Z build-std-features=backtrace,panic-unwind \
    && ldd_output="$(ldd "./target/$RUST_TARGET/release/$APP_NAME")" \
    && printf '%s\n' "$ldd_output" \
    && ! printf '%s\n' "$ldd_output" | grep -q 'not found' \
    && mkdir -p /out \
    && cp "./target/$RUST_TARGET/release/$APP_NAME" "/out/$APP_NAME" \
    && cp "./target/$RUST_TARGET/release/minecraft-seed" /out/minecraft-seed \
    && mkdir -p /out/minecraft-seed-licenses \
    && cp tools/minecraft-seed/LICENSE tools/minecraft-seed/THIRD_PARTY_NOTICES.md /out/minecraft-seed-licenses/

FROM scratch AS artifact
COPY --from=host-release /out/ /

# Separate from host-release: preserve symbols/relocations until BOLT finishes.
# PGO merging uses llvm-profdata from this exact Rust compiler, not Debian LLVM.
FROM rustlang/rust:${RUST_DOCKER_TAG} AS optimization-builder
ENV RUST_MIN_STACK=33554432
WORKDIR /workspace
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        binutils bolt-19 ca-certificates clang git gzip libpq-dev libzstd-dev lld make perl pkg-config zstd \
    && rm -rf /var/lib/apt/lists/* \
    && test -x /usr/lib/llvm-19/bin/llvm-bolt \
    && test -x /usr/bin/merge-fdata-19 \
    && test -s /usr/lib/llvm-19/lib/libbolt_rt_instr.a
# A new nightly invalidates Rust layers while retaining the native tool packages.
ARG OPTIMIZATION_RUST_TOOLCHAIN=${RUST_VERSION}
ARG CYHDEV_BUILD_TOOLCHAIN=${OPTIMIZATION_RUST_TOOLCHAIN}
ENV RUSTUP_TOOLCHAIN="${CYHDEV_BUILD_TOOLCHAIN}"
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src --component llvm-tools-preview
COPY . ./
COPY --from=frontend /workspace/solid-csr-spa-template/dist/ solid-csr-spa-template/dist/
ARG APP_BUILD_EPOCH
ENV APP_BUILD_EPOCH="${APP_BUILD_EPOCH}"
# Pumpkin's data crate needs Minecraft's vanilla datapack, which its build script
# downloads from Mojang inside the server jar when the checkout lacks it. The
# campaign compiles offline, so the datapack is extracted into Pumpkin's checkout
# here instead, from a jar pinned by digest. A Pumpkin upgrade that names another
# Minecraft version fails this step until these values are updated: the SHA-1
# that names the jar comes from Mojang's version manifest, and the SHA-256 from
# the downloaded jar once its SHA-1 matches.
ARG MINECRAFT_SERVER_VERSION=26.3
ARG MINECRAFT_SERVER_JAR_SHA1=33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c
ARG MINECRAFT_SERVER_JAR_SHA256=d052f14d7a173734fba553711e5b570162e2f2a313267ee31a21b975a679be64
# Fetch once so baseline, training and profile-use compilation can run offline.
# build-std uses a separate lockfile in the compiler's bundled library sources.
RUN cargo fetch --locked \
    && cargo fetch --locked --manifest-path "$(rustc --print sysroot)/lib/rustlib/src/rust/library/Cargo.toml" \
    && for build_script in "$CARGO_HOME"/git/checkouts/pumpkin-*/*/crates/pumpkin-data/build.rs; do \
        [ -f "$build_script" ] || continue; \
        assets="${build_script%/crates/pumpkin-data/build.rs}/assets"; \
        required="$(sed -n 's/^const MC_VERSION: &str = "\(.*\)";$/\1/p' "$build_script")"; \
        if [ "$required" != "$MINECRAFT_SERVER_VERSION" ]; then \
            echo "Pumpkin needs Minecraft ${required:-<unknown>} data; update the MINECRAFT_SERVER_* arguments" >&2; \
            exit 1; \
        fi; \
        if [ ! -s /tmp/minecraft-server.jar ]; then \
            curl --fail --silent --show-error --proto '=https' --tlsv1.2 --output /tmp/minecraft-server.jar \
                "https://piston-data.mojang.com/v1/objects/${MINECRAFT_SERVER_JAR_SHA1}/server.jar" \
            && echo "${MINECRAFT_SERVER_JAR_SHA256}  /tmp/minecraft-server.jar" | sha256sum --check --strict - \
            || exit 1; \
        fi; \
        unzip -p /tmp/minecraft-server.jar "META-INF/versions/${required}/server-${required}.jar" > /tmp/minecraft-server-inner.jar \
        && unzip -q -o /tmp/minecraft-server-inner.jar 'data/*' -d "$assets/datapack" \
        && test -d "$assets/datapack/data/minecraft" \
        && { [ -d "$assets/datapack/data/c" ] || cp -R "$assets/conventional_tags/data/c" "$assets/datapack/data/c"; } \
        || exit 1; \
    done \
    && rm -f /tmp/minecraft-server.jar /tmp/minecraft-server-inner.jar \
    # Some crate archives contain owner-only source modes; compilation uses the host UID.
    && chmod -R a+rX "$CARGO_HOME/registry" "$CARGO_HOME/git" "$(rustc --print sysroot)/lib/rustlib/src"

# The reviewed digest above keeps compiler fingerprints stable across local
# builds. Updating the tag or digest is an explicit toolchain upgrade.
FROM rustlang/rust:${RUST_ALPINE_DOCKER_TAG} AS rust-base
ARG APP_NAME
ARG RUST_TARGET=x86_64-unknown-linux-musl
ENV RUSTUP_TOOLCHAIN="${RUST_VERSION}"
WORKDIR /workspace

# Install native build dependencies required by the bundled C libraries.
RUN apk add --no-cache clang lld musl-dev git ca-certificates postgresql-dev upx zstd-static pkgconf make perl \
    && rustup component add rust-src --toolchain "$RUSTUP_TOOLCHAIN"

# Build-time only; this avoids rustc stack overflow compiling Pumpkin's generated tables.
ENV RUST_MIN_STACK=33554432

# Compile the current backend in the development profile. This stage also
# consumes the frontend output because the backend embeds that directory.
FROM rust-base AS smoke-build
ARG APP_NAME
COPY . ./
# Frontend correctness is checked by `cargo xtask frontend-check`. A deterministic placeholder is
# sufficient to compile and lay out the backend development image without
# coupling this smoke target to production frontend bundling.
RUN mkdir -p solid-csr-spa-template/dist \
    && printf '%s\n' '<!doctype html><title>backend smoke</title>' > solid-csr-spa-template/dist/index.html
RUN --mount=type=cache,target=/workspace/target/,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git/db,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/registry/,sharing=locked \
    cargo build --locked --package "$APP_NAME" --package minecraft-seed && \
    cp "./target/debug/$APP_NAME" /bin/server && \
    cp ./target/debug/minecraft-seed /bin/minecraft-seed

# A runnable development-profile layout used by `cargo xtask image-smoke`.
# Runtime secrets remain injected by the caller; the build only verifies that
# the executable and immutable Geo-IP assets land at their runtime paths.
FROM alpine:${ALPINE_DOCKER_TAG} AS smoke
RUN apk add --no-cache ca-certificates libgcc libpq
WORKDIR /app
COPY --from=smoke-build /bin/server /app/server
COPY --from=smoke-build /bin/minecraft-seed /app/minecraft-seed
COPY tools/minecraft-seed/LICENSE tools/minecraft-seed/THIRD_PARTY_NOTICES.md /app/minecraft-seed-licenses/
COPY --chmod=0444 rust-be-template/new_bundle_ipv4.db rust-be-template/new_bundle_ipv6.db /app/
RUN test -x /app/server \
    && test -x /app/minecraft-seed \
    && test -s /app/new_bundle_ipv4.db \
    && test -s /app/new_bundle_ipv6.db \
    && (ldd /app/server >/tmp/server-ldd.txt 2>&1 || true) \
    && ! grep -q "not found" /tmp/server-ldd.txt \
    && rm /tmp/server-ldd.txt \
    && mkdir -p /app/logs /app/data/search_index \
    && chown 65532:65532 /app/logs /app/data/search_index \
    && chmod 0700 /app/logs /app/data/search_index
ENV HOST_IP="0.0.0.0"
ENV HOST_PORT="443"
ENV SSL_CERT_FILE="/etc/ssl/certs/ca-certificates.crt"
# Match the final image's unprivileged user and write paths so this layout
# exercises the same permissions.
USER 65532:65532
CMD ["/app/server"]

FROM rust-base AS build
ARG APP_NAME
ARG RUST_TARGET=x86_64-unknown-linux-musl
COPY . ./
COPY --from=frontend /workspace/solid-csr-spa-template/dist/ solid-csr-spa-template/dist/
ARG APP_BUILD_EPOCH
ARG SOURCE_DATE_EPOCH

# Rebuild the standard library with the release profile from Cargo.toml so the
# application and sysroot share the same optimization, LTO, and panic settings.
RUN --mount=type=cache,target=/workspace/target/,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git/db,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/registry/,sharing=locked \
    build_epoch="${APP_BUILD_EPOCH:-${SOURCE_DATE_EPOCH:-$(date +%s)}}" \
    && APP_BUILD_EPOCH="$build_epoch" \
    cargo build --locked --release --package "$APP_NAME" --package minecraft-seed --target "$RUST_TARGET" \
        -Z build-std=core,alloc,std,panic_unwind \
        -Z build-std-features=backtrace,panic-unwind && \
    upx --lzma --best "./target/$RUST_TARGET/release/$APP_NAME" && \
    cp "./target/$RUST_TARGET/release/$APP_NAME" /bin/server && \
    cp "./target/$RUST_TARGET/release/minecraft-seed" /bin/minecraft-seed

# Empty runtime directories for the scratch image, which has no shell to create
# them. COPY --from preserves these owners and modes, including the sticky bit.
# The backend resolves ./logs (tracing appender and zstd log compression) and
# ./data/search_index (default SEARCH_INDEX_PATH) against WORKDIR /bin, and
# tempfile uploads plus photo batch staging use /tmp.
FROM alpine:${ALPINE_DOCKER_TAG} AS runtime-layout
RUN mkdir -p /runtime/tmp /runtime/bin/logs /runtime/bin/data/search_index \
    && chmod 1777 /runtime/tmp \
    && chown 65532:65532 /runtime/bin/logs /runtime/bin/data/search_index \
    && chmod 0700 /runtime/bin/logs /runtime/bin/data/search_index
# Mount point for the KCNA archive snapshot, the default of KCNA_ARCHIVE_DIR
# (data/kcna_archive under WORKDIR /bin). The snapshot is deployed as data and is
# never baked into the image; the backend only reads it, so the directory is
# root-owned and read-only. Left empty, the archive routes report it as not
# installed.
RUN mkdir -p /runtime/bin/data/kcna_archive \
    && chmod 0555 /runtime/bin/data/kcna_archive

# --- Final Stage ---
FROM scratch AS final

WORKDIR /bin

COPY --from=runtime-layout /runtime/ /

# Root-owned and read-only for the runtime user: the executable, the CA bundle,
# and the Geo-IP bundles, whose modes are set explicitly so a restrictive
# checkout umask cannot make them unreadable.
COPY --from=build --chmod=0555 /bin/server /bin/server
COPY --from=build --chmod=0555 /bin/minecraft-seed /bin/minecraft-seed
COPY --chmod=0444 tools/minecraft-seed/LICENSE tools/minecraft-seed/THIRD_PARTY_NOTICES.md /bin/minecraft-seed-licenses/
COPY --from=build --chmod=0444 /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --chmod=0444 rust-be-template/new_bundle_ipv4.db rust-be-template/new_bundle_ipv6.db /bin/

# Set non-secret defaults. Inject database and service credentials at runtime.
ENV HOST_IP="0.0.0.0"
ENV HOST_PORT="443"
ENV SSL_CERT_FILE="/etc/ssl/certs/ca-certificates.crt"

# Run as a numeric unprivileged user; scratch has no /etc/passwd to resolve a
# name. Binding 443 without CAP_NET_BIND_SERVICE relies on Docker setting
# net.ipv4.ip_unprivileged_port_start=0 in each container network namespace,
# which it does for every network mode except host. Under host networking or a
# runtime without that default, set HOST_PORT above 1023 or set the sysctl.
USER 65532:65532

# Expose the application port
EXPOSE 443

# Expose the WebRTC SFU UDP range (set RTC_UDP_PORT_START to match when RTC is enabled)
EXPOSE 3478-3541/udp

# Set the command to run the application
CMD ["/bin/server"]
