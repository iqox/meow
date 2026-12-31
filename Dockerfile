FROM rust:1.100-bookworm AS build
WORKDIR /meow
COPY . .
RUN cargo build --release --locked -p meow

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --user-group --no-create-home meow \
    && install -d -o meow -g meow /data
COPY --from=build /meow/target/release/meow /usr/local/bin/meow
COPY --from=build /meow/LICENSE /usr/share/doc/meow/LICENSE
USER 10001:10001
WORKDIR /data
VOLUME /data
EXPOSE 19132/tcp 19132/udp
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/meow"]
