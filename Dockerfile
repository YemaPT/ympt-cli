FROM rust:alpine AS build
RUN apk add --no-cache build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY examples examples
COPY src src
COPY ui/web.tar.gz ui/web.tar.gz
RUN target=$(rustc -vV | sed -n "s/^host: //p") && \
    RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release --target "$target" && \
    cp "target/$target/release/ympt" /ympt

FROM alpine:3.22 AS runtime
RUN apk add --no-cache tzdata && mkdir -p /rootfs/tmp && chmod 1777 /rootfs/tmp
FROM scratch
COPY --from=runtime /usr/share/zoneinfo /usr/share/zoneinfo
COPY --from=runtime /rootfs/ /
COPY --from=build /ympt /usr/local/bin/ympt
ENV HOME=/root YMPT_HOME=/root/.ympt PATH=/usr/local/bin
VOLUME ["/root/.ympt"]
EXPOSE 28732
HEALTHCHECK --interval=30s --timeout=5s --retries=2 CMD ["/usr/local/bin/ympt","daemon","--health","--quiet"]
ENTRYPOINT ["/usr/local/bin/ympt"]
CMD ["daemon"]
