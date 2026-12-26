FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
# Downloads and compiled dependencies stay on the build machine between two builds.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin happenings \
    && install -D target/release/happenings /out/happenings \
    && mkdir -p /out/data

# No shell, no package manager, no root: only the program and what it links to.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/happenings /usr/local/bin/happenings
COPY --from=build --chown=nonroot:nonroot /out/data /data
ENV HAPPENINGS_DATA_DIR=/data HAPPENINGS_VENUES_DIR=/venues
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD ["/usr/local/bin/happenings", "health"]
CMD ["/usr/local/bin/happenings"]
