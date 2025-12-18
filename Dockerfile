# 多阶段构建 - BIE节点镜像
# 阶段1: 构建阶段
FROM rust:latest as builder

# 安装构建依赖（包括clang用于bindgen）
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    protobuf-compiler \
    clang \
    llvm-dev \
    libclang-dev \
    cmake \
    && rm -rf /var/lib/apt/lists/*

# 验证Cargo版本
RUN cargo --version

WORKDIR /app

# 复制proto文件到构建上下文
COPY backend/proto/bie.proto ./proto/bie.proto

# 复制Cargo配置
COPY backend/node/Cargo.toml backend/node/Cargo.lock ./

# 创建build.rs，使用正确的proto路径（适配Docker构建上下文）
RUN echo 'fn main() { tonic_build::configure().compile(&["proto/bie.proto"], &["proto"]).unwrap(); }' > build.rs

# 创建src目录并复制源代码
COPY backend/node/src ./src

# 构建release版本
RUN cargo build --release --bin bie-node

# 阶段2: 运行阶段 (使用与构建阶段相同的glibc版本)
FROM debian:trixie-slim

# 安装运行时依赖
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libstdc++6 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# 从构建阶段复制二进制文件
COPY --from=builder /app/target/release/bie-node /usr/local/bin/bie-node

# 复制genesis.json（如果存在）
COPY backend/node/genesis.json /app/genesis.json

# 创建状态目录
RUN mkdir -p /var/lib/bie

# 暴露gRPC端口
EXPOSE 50051

# 设置环境变量默认值
ENV NODE_NUMBER=1
ENV GRPC_PORT=50051
ENV STATE_PATH=/var/lib/bie
ENV GENESIS_PATH=/app/genesis.json

# 运行节点
CMD ["bie-node"]

