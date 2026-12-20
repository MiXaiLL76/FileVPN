FROM rust:1.97-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY docs/assets/filevpn.ico docs/assets/filevpn.rc docs/assets/
COPY src/ src/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release && cp /build/target/release/filevpn /filevpn

FROM scratch AS linux-artifact
COPY --from=build /filevpn /filevpn

FROM rust:1.97-bookworm AS windows-build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake gcc-mingw-w64-x86-64-win32 \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY docs/assets/filevpn.ico docs/assets/filevpn.rc docs/assets/
COPY src/ src/
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C link-arg=-static-libgcc"
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release --target x86_64-pc-windows-gnu \
    && cp target/x86_64-pc-windows-gnu/release/filevpn.exe /filevpn.exe

FROM scratch AS windows-artifact
COPY --from=windows-build /filevpn.exe /filevpn.exe

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /filevpn /usr/local/bin/filevpn
USER 65532:65532
ENTRYPOINT ["filevpn"]
CMD ["--help"]

FROM runtime AS production
