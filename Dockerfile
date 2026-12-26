# Q-LX (Rust only): one static binary with public/ embedded (crates/studio-lx/build.rs).
#   docker build -t qlx .
#   docker run --rm -p 8080:8080 -v qlx-data:/data qlx
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /build
# Optional cargo features. Default none. Launch: build arg CARGO_FEATURES=dev-tools.
ARG CARGO_FEATURES=""
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# Every workspace member listed in Cargo.toml must be present or cargo fails to load the manifest.
COPY tools/soak ./tools/soak
COPY public ./public
# The starter shows are built into the program.
COPY examples ./examples
RUN cargo build --release --locked -p studio-lx --bin studio-lx ${CARGO_FEATURES:+--features $CARGO_FEATURES} && strip target/release/studio-lx

FROM alpine:3.20
COPY --from=build /build/target/release/studio-lx /usr/local/bin/studio-lx
# The server needs an existing show file; the first start seeds /data from this sample.
COPY test/fixtures/sample-show.qlx.json /usr/local/share/qlx/sample-show.qlx.json
# The show file, its live state and the event log live in /data, outside the image.
RUN adduser -D -H -u 1000 qlx && mkdir -p /data && chown qlx:qlx /data
VOLUME /data
# Demo branch: the public demo. The show, outputs and settings options above are ignored.
ENV QLX_DEMO=1
ENV LX_SHOW=/data/show.qlx.json LX_ARGS=""
# HTTP + panels only (the hosted deploy takes its port from EXPOSE). RossTalk 7788, closures 7789,
# OSC 8000 and sACN need --network host.
EXPOSE 8080
USER qlx
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD wget -qO- "http://localhost:${LX_PORT:-8080}/api/health" >/dev/null || exit 1
CMD ["sh", "-c", "exec studio-lx --show=$LX_SHOW --seed=/usr/local/share/qlx/sample-show.qlx.json ${LX_PORT:+--port=$LX_PORT} ${LX_ARGS}"]
