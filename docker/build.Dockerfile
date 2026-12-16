FROM node:26-alpine AS workspace-ui
WORKDIR /ui
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1.96.0-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./dualcontextrust/
COPY src ./dualcontextrust/src
WORKDIR /src/dualcontextrust
RUN tr -d '\r' < Cargo.lock \
    | sed -n 's|^source = "git+https://github\.com/hikaMaeng/ruvent\.git?tag=[^#"]*#\([0-9a-f]\{40\}\)"$|\1|p' \
    | sort -u > /ruvent-revision \
    && test "$(wc -l < /ruvent-revision)" -eq 1
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/dualcontextrust/target \
    cargo build --locked --release && cp target/release/dualcontextrust /dualcontextrust

FROM scratch
COPY --from=build /dualcontextrust /
COPY --from=build /ruvent-revision /
COPY --from=workspace-ui /ui/dist /workspace-ui
COPY scripts/commonsense /commonsense
