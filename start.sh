#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

for p in 50051 50052 50053; do lsof -ti :"$p" | xargs -r kill -9 || true; done

GENESIS_PATH="$(pwd)/genesis.json"

NODE_NUMBER=0 DEV_AUTO_COMMIT=1 GRPC_PORT=50051 STATE_PATH=bie-state-a BOOTSTRAP_NODES=127.0.0.1:50052,127.0.0.1:50053 GENESIS_PATH="$GENESIS_PATH" cargo run --bin bie-node &
NODE_NUMBER=1 DEV_AUTO_COMMIT=1 GRPC_PORT=50052 STATE_PATH=bie-state-b BOOTSTRAP_NODES=127.0.0.1:50051,127.0.0.1:50053 GENESIS_PATH="$GENESIS_PATH" cargo run --bin bie-node &
NODE_NUMBER=2 DEV_AUTO_COMMIT=0 GRPC_PORT=50053 STATE_PATH=bie-state-c BOOTSTRAP_NODES=127.0.0.1:50051,127.0.0.1:50052 GENESIS_PATH="$GENESIS_PATH" cargo run --bin bie-node &

wait
