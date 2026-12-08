# rainbird-api. Built from api/ by CI and published to Docker Hub as
# peavers/rainbird.
#
# No BuildKit secret and no registry credential: every crate is public.
#
# The cache mounts persist cargo's state between builds and live in the
# builder, not the image, so the binary is copied OUT inside the same RUN; a
# later `COPY --from` cannot see into a cache mount.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo/ .cargo/
COPY src/ src/
# The schema, built into the binary (sqlx::migrate!).
COPY migrations/ migrations/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked --bin rainbird-api \
    && cp target/release/rainbird-api /rainbird-api

# No trust store: the one host it calls is the controller, whose certificate
# is self-signed (see controller.rs).
FROM debian:bookworm-slim
# /data is the api's own, so a fresh volume mounted there is writable.
RUN useradd -u 65532 -r -s /usr/sbin/nologin rainbird \
    && install -d -o 65532 -g 65532 -m 0700 /data
COPY --from=build /rainbird-api /usr/local/bin/rainbird-api
ENV DATA_DIR=/data
VOLUME /data
USER 65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/rainbird-api"]
