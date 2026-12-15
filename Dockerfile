FROM rust:alpine AS build
RUN apk add --no-cache build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY examples examples
COPY src src
RUN target=$(rustc -vV | sed -n "s/^host: //p") && \
    RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release --target "$target" && \
    cp "target/$target/release/ympt" /ympt

FROM scratch
COPY --from=build /ympt /usr/local/bin/ympt
ENV HOME=/root YMPT_HOME=/root/.ympt PATH=/usr/local/bin
VOLUME ["/root/.ympt"]
HEALTHCHECK --interval=30s --timeout=5s --retries=2 CMD ["/usr/local/bin/ympt","daemon","--health","--quiet"]
ENTRYPOINT ["/usr/local/bin/ympt"]
CMD ["daemon"]
