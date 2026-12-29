# syntax=docker/dockerfile:1

FROM rust:1.100.1-slim-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY schema ./schema
RUN cargo build --release --locked \
    && cp target/release/otti-infra /otti-infra

FROM debian:bookworm-slim AS runtime
# git drives repository sync and apply revision reads; openssh-client
# drives fleet transports from workflow runners.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git openssh-client \
    && rm -rf /var/lib/apt/lists/* \
    && printf '[safe]\n\tdirectory = *\n' > /etc/gitconfig
RUN groupadd --gid 65532 otti \
    && useradd --uid 65532 --gid otti --home-dir /home/otti --create-home otti
COPY --from=build /otti-infra /usr/local/bin/otti-infra
ENV HOME=/home/otti
USER otti
ENTRYPOINT ["/usr/local/bin/otti-infra"]
CMD ["--help"]
