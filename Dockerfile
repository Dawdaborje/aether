# The `aether` server with its web app. Migrations, seeds, capabilities and docs are compiled into the binary.
#
#   docker build -t aether .
#   docker run -p 7890:7890 -v ./aether.toml:/etc/aether/aether.toml:ro -v aether-data:/var/lib/aether aether
#
# Set `app_dir = "/var/lib/aether"` in the mounted aether.toml. SurrealDB runs separately.

FROM node:22-bookworm-slim AS web
WORKDIR /src/web
RUN corepack enable && corepack prepare pnpm@12.23.0 --activate
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm run build

FROM rust:1-bookworm AS app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p aether

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home-dir /var/lib/aether --create-home aether
COPY --from=app /src/target/release/aether /usr/local/bin/aether
COPY --from=web /src/web/build /usr/share/aether/web
ENV AETHER_WEB_BUILD=/usr/share/aether/web
USER aether
WORKDIR /var/lib/aether
VOLUME /var/lib/aether
EXPOSE 7890
ENTRYPOINT ["aether"]
CMD ["-c", "/etc/aether/aether.toml", "--serve", "0.0.0.0:7890"]
