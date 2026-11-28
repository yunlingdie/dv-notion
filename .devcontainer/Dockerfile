# 使用包含 Rust 和 Cargo 的官方开发容器镜像。
FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

# 安装 SQLite 命令行工具，以及 Rust 依赖可能需要的 SQLite、OpenSSL 编译库。
RUN apt-get update \
    && apt-get install -y --no-install-recommends sqlite3 libsqlite3-dev pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
