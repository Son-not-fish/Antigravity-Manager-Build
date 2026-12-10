#!/usr/bin/env bash
# macOS 本地终端交叉编译 Windows NSIS 安装包 (.exe) 脚本
# 用法（直接以普通用户在 macOS 终端执行，无需加 sudo）：
#   bash scripts/build-windows-from-mac.sh

set -eo pipefail

SCRIPT_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
REPO_ROOT="$(cd "$(dirname "${SCRIPT_PATH}")/.." && pwd)"

# 0. 如果误用了 sudo，自动切回原普通用户执行（Homebrew 禁止 root 运行，且避免 target/node_modules 权限变成 root）
if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "${SUDO_USER}" != "root" ]; then
  echo "==> 检测到使用了 sudo，自动切换回普通用户 [${SUDO_USER}] 执行（Homebrew 与 Cargo 不允许在 root 下运行）..."
  exec sudo -u "${SUDO_USER}" -H /bin/bash "${SCRIPT_PATH}" "$@"
fi

cd "${REPO_ROOT}"

# 1. 自动补齐 macOS 常见开发环境 PATH（兼容 Homebrew Apple Silicon / Intel、Rustup、nvm、volta、fnm）
for candidate_dir in \
  "/opt/homebrew/bin" \
  "/opt/homebrew/sbin" \
  "/opt/homebrew/opt/rustup/bin" \
  "/usr/local/bin" \
  "/usr/local/sbin" \
  "/usr/local/opt/rustup/bin" \
  "${HOME}/.cargo/bin" \
  "${HOME}/.volta/bin" \
  "${HOME}/.local/share/fnm"
do
  if [ -d "${candidate_dir}" ]; then
    export PATH="${candidate_dir}:${PATH}"
  fi
done

# 若通过 nvm 安装了 Node.js，自动挂载最新版本目录
if ! command -v node >/dev/null 2>&1 && [ -d "${HOME}/.nvm/versions/node" ]; then
  LATEST_NVM_NODE="$(ls -1d "${HOME}/.nvm/versions/node/"v* 2>/dev/null | sort -V | tail -n 1 || true)"
  if [ -n "${LATEST_NVM_NODE}" ] && [ -d "${LATEST_NVM_NODE}/bin" ]; then
    export PATH="${LATEST_NVM_NODE}/bin:${PATH}"
  fi
fi

# 若通过 fnm 管理 Node.js，初始化 fnm 环境
if ! command -v node >/dev/null 2>&1 && command -v fnm >/dev/null 2>&1; then
  eval "$(fnm env 2>/dev/null || true)"
fi

echo "==> [1/5] 检查 macOS 基础与交叉编译工具链..."

if ! command -v brew >/dev/null 2>&1; then
  echo "提示: 未检测到 Homebrew (brew)。若缺少依赖请先安装 Homebrew: https://brew.sh" >&2
fi

# 若缺少 node / npm，且本机有 brew，自动通过 brew 安装 node
if ! command -v node >/dev/null 2>&1 || ! command -v npm >/dev/null 2>&1; then
  if command -v brew >/dev/null 2>&1; then
    echo "==> 未检测到 Node.js，正在通过 Homebrew 自动安装 node..."
    brew install node
  else
    echo "错误: 未找到 node 或 npm，请先安装 Node.js (>=20): https://nodejs.org" >&2
    exit 1
  fi
fi

# 若缺少 rustup / cargo，自动通过官方 rustup 静默安装 stable 工具链
if ! command -v rustup >/dev/null 2>&1 || ! command -v cargo >/dev/null 2>&1; then
  echo "==> 未检测到 Rust 工具链 (rustup/cargo)，正在自动安装官方 Rust stable..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
  if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
  fi
fi

# 检查交叉编译所需的 Homebrew 包（nsis / cmake / ninja / nasm / llvm / cargo-xwin）
BREW_PACKAGES_TO_INSTALL=""
command -v makensis >/dev/null 2>&1 || BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} nsis"
command -v cmake >/dev/null 2>&1 || BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} cmake"
command -v ninja >/dev/null 2>&1 || BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} ninja"
command -v nasm >/dev/null 2>&1 || BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} nasm"

if [ ! -x "/opt/homebrew/opt/llvm/bin/clang-cl" ] && [ ! -x "/usr/local/opt/llvm/bin/clang-cl" ] && ! command -v clang-cl >/dev/null 2>&1; then
  BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} llvm"
fi

if ! command -v cargo-xwin >/dev/null 2>&1; then
  BREW_PACKAGES_TO_INSTALL="${BREW_PACKAGES_TO_INSTALL} cargo-xwin"
fi

if [ -n "${BREW_PACKAGES_TO_INSTALL}" ]; then
  if command -v brew >/dev/null 2>&1; then
    echo "==> 正在通过 Homebrew 安装交叉编译组件:${BREW_PACKAGES_TO_INSTALL} ..."
    # shellcheck disable=SC2086
    brew install ${BREW_PACKAGES_TO_INSTALL}
  else
    echo "错误: 缺少交叉编译组件 (${BREW_PACKAGES_TO_INSTALL})，请先安装 Homebrew 后执行: brew install${BREW_PACKAGES_TO_INSTALL}" >&2
    exit 1
  fi
fi

# 挂载 Homebrew LLVM 路径与 LIBCLANG_PATH（供 boring-sys2 / bindgen / cargo-xwin 使用）
if [ -d "/opt/homebrew/opt/llvm/bin" ]; then
  export PATH="/opt/homebrew/opt/llvm/bin:${PATH}"
  export LIBCLANG_PATH="/opt/homebrew/opt/llvm/lib"
elif [ -d "/usr/local/opt/llvm/bin" ]; then
  export PATH="/usr/local/opt/llvm/bin:${PATH}"
  export LIBCLANG_PATH="/usr/local/opt/llvm/lib"
fi

# 指定 CMake 使用 Ninja 生成器交叉编译 BoringSSL
export CMAKE_GENERATOR="Ninja"

echo "==> [2/5] 确保添加 Rust Windows 目标 (x86_64-pc-windows-msvc)..."
rustup target add x86_64-pc-windows-msvc
if ! command -v cargo-xwin >/dev/null 2>&1; then
  cargo install --locked cargo-xwin
fi

if [ ! -d "node_modules" ]; then
  echo "==> [3/5] 安装前端依赖 (npm install --legacy-peer-deps)..."
  npm install --legacy-peer-deps
else
  echo "==> [3/5] 已存在 node_modules，跳过前端依赖安装。"
fi

echo "==> [4/5] 开始交叉编译 Windows x64 NSIS 安装包 (.exe)..."
if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "    未设置 TAURI_SIGNING_PRIVATE_KEY，已自动关闭 updater 签名产物以确保本地打包顺利完成。"
  npm run tauri build -- \
    --runner cargo-xwin \
    --target x86_64-pc-windows-msvc \
    --bundles nsis \
    --config '{"bundle":{"createUpdaterArtifacts":false}}'
else
  npm run tauri build -- \
    --runner cargo-xwin \
    --target x86_64-pc-windows-msvc \
    --bundles nsis
fi

echo "==> [5/5] 收集可安装 .exe 产物..."
mkdir -p "${REPO_ROOT}/dist-windows"
FOUND=0
for exe in src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe; do
  if [ -f "${exe}" ]; then
    cp -f "${exe}" "${REPO_ROOT}/dist-windows/"
    cp -f "${exe}" "${REPO_ROOT}/dist-windows/Antigravity-Manager-Setup.exe"
    FOUND=1
    echo "构建成功！Windows 安装包已生成："
    echo "  - ${REPO_ROOT}/dist-windows/$(basename "${exe}")"
    echo "  - ${REPO_ROOT}/dist-windows/Antigravity-Manager-Setup.exe"
  fi
done

if [ "${FOUND}" -eq 0 ]; then
  echo "未找到生成的 .exe 安装包，请检查上方编译输出。" >&2
  exit 1
fi
