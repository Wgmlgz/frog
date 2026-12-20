FROM node:22-bookworm-slim AS frontend
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci
COPY src src
COPY public public
COPY index.html tsconfig*.json vite.config.ts ./
RUN npm run build

FROM rust:1.96-bookworm AS backend
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY --from=frontend /build/dist dist
COPY docs/home-connect/bosch-dishwasher-catalog.json docs/home-connect/
COPY src-tauri src-tauri
COPY tauri-plugin-tv-python tauri-plugin-tv-python
WORKDIR /build/src-tauri
ENV TAURI_CONFIG="{\"bundle\":{\"externalBin\":[]}}"
RUN cargo build --locked --release --bin frog

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libwebkit2gtk-4.1-0 libayatana-appindicator3-1 librsvg2-2 \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 /data
COPY --from=backend /build/src-tauri/target/release/frog /usr/local/bin/frog
USER 10001:10001
EXPOSE 47921
ENTRYPOINT ["/usr/local/bin/frog", "--headless", "/data"]
