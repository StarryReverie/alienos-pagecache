#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
MODEL_DIR="$ROOT/src/user/capps/models"
mkdir -p "$MODEL_DIR"

curl -L --fail -o "$MODEL_DIR/stories260K.bin" \
  https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/stories260K.bin
curl -L --fail -o "$MODEL_DIR/tok512.bin" \
  https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/tok512.bin
