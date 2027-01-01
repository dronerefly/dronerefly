# syntax=docker/dockerfile:1
# The server with the web app. From the root of the repository:
#   docker build -f apps/server/Dockerfile -t dronerefly-server .
# Both are built on the machine's own processor, and the server made for the one asked: no emulation.

FROM --platform=$BUILDPLATFORM rust:1-slim-trixie AS rust
WORKDIR /src

FROM rust AS app
# A C compiler that knows WebAssembly, for zstd
RUN apt-get update && apt-get install -y --no-install-recommends brotli clang llvm && rm -rf /var/lib/apt/lists/*
# NSH's crates take a lot of memory: with one for each processor, Docker may run out of it
ENV CARGO_BUILD_JOBS=4
# NSH's command line, of the version in apps/app/Cargo.toml, and wasm-bindgen's, of that in Cargo.lock
RUN rustup target add wasm32-unknown-unknown \
    && cargo install nsh-cli --version 0.12.0 --locked \
    && cargo install wasm-bindgen-cli --version 0.2.130 --locked
# NSH builds the app for this system too, to read what it ships
RUN apt-get update && apt-get install -y --no-install-recommends libgtk-4-dev pkg-config && rm -rf /var/lib/apt/lists/*
COPY . .
# NSH compresses its own files, beside themselves; then those it doesn't know
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=dronerefly-app,target=/src/target \
    cargo xtask app && mv apps/app/dist /app \
    && find /app -type f \( -name '*.svg' -o -name '*.tzb' \) -exec gzip -9 -k {} + -exec brotli -q 11 -k {} +

FROM rust AS server
# The C compilers of SQLite and of the cryptography, for each processor
RUN apt-get update && apt-get install -y --no-install-recommends \
        gcc libc6-dev gcc-aarch64-linux-gnu libc6-dev-arm64-cross gcc-x86-64-linux-gnu libc6-dev-amd64-cross \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
COPY . .
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=dronerefly-server,target=/src/target \
    case "$TARGETARCH" in \
        arm64) target=aarch64-unknown-linux-gnu ;; \
        amd64) target=x86_64-unknown-linux-gnu ;; \
        *) echo "no server for $TARGETARCH"; exit 1 ;; \
    esac \
    && cargo build --release --locked -p dronerefly-server --target "$target" --config 'profile.release.strip=true' \
    && mkdir -p /out/data && cp "target/$target/release/dronerefly-server" /out/

# No shell nor anything else to keep up to date, and a user without rights: 65532
FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=server /out/dronerefly-server /usr/local/bin/
COPY --from=app /app /app
COPY LICENSE /
COPY --from=server --chown=65532:65532 /out/data /data
ENV DRONEREFLY_DATA=/data DRONEREFLY_LISTEN=0.0.0.0:8080 DRONEREFLY_APP=/app
# The memory of a large log goes back to the system once it is read, rather than being kept
ENV MALLOC_MMAP_THRESHOLD_=131072
EXPOSE 8080
ENTRYPOINT ["dronerefly-server"]
