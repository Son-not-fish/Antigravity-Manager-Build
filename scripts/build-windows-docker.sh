#!/usr/bin/env bash
# 使用 Docker 容器一键打包 Windows x64 可安装 .exe (NSIS Installer) —— 默认全链路国内高速镜像源
# 宿主机无需安装 Homebrew / Rust / LLVM / NSIS，只需安装并启动 Docker Desktop（或 OrbStack）
# 用法：
#   bash scripts/build-windows-docker.sh
#   USE_MIRROR=false bash scripts/build-windows-docker.sh   # 如在海外环境可关闭国内源

set -eo pipefail

SCRIPT_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
REPO_ROOT="$(cd "$(dirname "${SCRIPT_PATH}")/.." && pwd)"
cd "${REPO_ROOT}"

# 自动补齐 macOS 常见 Docker CLI 路径
for ddir in \
  "/usr/local/bin" \
  "/opt/homebrew/bin" \
  "/Applications/Docker.app/Contents/Resources/bin" \
  "${HOME}/.docker/bin" \
  "${HOME}/.orbstack/bin"
do
  if [ -d "${ddir}" ]; then
    export PATH="${ddir}:${PATH}"
  fi
done

if ! command -v docker >/dev/null 2>&1; then
  echo "错误: 未检测到 docker 命令。请先在 Mac 上安装并启动 Docker Desktop (https://www.docker.com/products/docker-desktop/) 或 OrbStack。" >&2
  exit 1
fi

if ! docker info >/dev/null 2>&1; then
  echo "错误: Docker 守护进程未运行，请先打开 Docker Desktop 或 OrbStack 应用，等待启动完成后重试。" >&2
  exit 1
fi

OUT_DIR="${REPO_ROOT}/dist-windows"
mkdir -p "${OUT_DIR}"

PLATFORM_ARGS=""
if [ -n "${DOCKER_PLATFORM:-}" ]; then
  PLATFORM_ARGS="--platform=${DOCKER_PLATFORM}"
fi

# 默认启用全链路中国镜像源（Debian APT 阿里云/中科大/清华 + npmmirror + rsproxy + 阿里云/清华 PyPI + goproxy.cn）
USE_MIRROR_VAL="${USE_MIRROR:-true}"

# 若宿主机终端配置了本地代理 (127.0.0.1 / localhost)，转换为容器可访问的 host.docker.internal 供海外地址（如 GitHub）备用
RAW_HOST_PROXY="${HTTPS_PROXY:-${https_proxy:-${HTTP_PROXY:-${http_proxy:-}}}}"
DOCKER_HOST_PROXY=""
if [ -n "${RAW_HOST_PROXY}" ]; then
  DOCKER_HOST_PROXY="$(printf '%s' "${RAW_HOST_PROXY}" | sed -e 's#127\.0\.0\.1#host.docker.internal#g' -e 's#localhost#host.docker.internal#g')"
fi

echo "==> [阶段 1/2] 在 Node 20 容器中准备前端依赖并构建前端静态资源 (dist/)..."
docker run --rm \
  ${PLATFORM_ARGS} \
  --add-host=host.docker.internal:host-gateway \
  -e "USE_MIRROR=${USE_MIRROR_VAL}" \
  -v "${REPO_ROOT}:/workspace" \
  -v "ag_win_node_modules:/workspace/node_modules" \
  -v "ag_win_npm_cache:/root/.npm" \
  -w /workspace \
  node:20-trixie-slim \
  bash -ec '
    if [ "${USE_MIRROR}" != "false" ] && [ "${USE_MIRROR}" != "0" ]; then
      npm config set registry https://registry.npmmirror.com
    fi
    if [ ! -x "./node_modules/.bin/tauri" ] || [ ! -x "./node_modules/.bin/vite" ]; then
      echo "    正在通过国内镜像 (registry.npmmirror.com) 安装前端依赖..."
      npm install --legacy-peer-deps --no-audit --no-fund
    else
      echo "    已命中 node_modules 缓存卷，跳过 npm install。"
    fi
    npm run build
  '

echo "==> [阶段 2/2] 在 Rust (Debian Trixie) 交叉编译容器中构建 Windows x64 NSIS 安装包 (.exe)..."
docker run --rm \
  ${PLATFORM_ARGS} \
  --add-host=host.docker.internal:host-gateway \
  -e "USE_MIRROR=${USE_MIRROR_VAL}" \
  -e "CANDIDATE_PROXY=${DOCKER_HOST_PROXY}" \
  -e "TAURI_SIGNING_PRIVATE_KEY=${TAURI_SIGNING_PRIVATE_KEY:-}" \
  -e "TAURI_SIGNING_PRIVATE_KEY_PASSWORD=${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" \
  -e "CARGO_TARGET_DIR=/cache/target-win" \
  -e "CARGO_HTTP_MULTIPLEXING=false" \
  -e "CARGO_HTTP_LOW_SPEED_LIMIT=1" \
  -e "CARGO_HTTP_TIMEOUT=180" \
  -e "CARGO_NET_RETRY=5" \
  -e "CMAKE_GENERATOR=Ninja" \
  -e "XWIN_ARCH=x86_64" \
  -e "_CL_=-Wno-error" \
  -v "${REPO_ROOT}:/workspace" \
  -v "ag_win_apt_cache:/var/cache/apt/archives" \
  -v "ag_win_node_modules:/workspace/node_modules" \
  -v "ag_win_cargo_registry:/usr/local/cargo/registry" \
  -v "ag_win_cargo_git:/usr/local/cargo/git" \
  -v "ag_win_xwin_cache:/root/.cache/cargo-xwin" \
  -v "ag_win_tauri_cache:/root/.cache/tauri" \
  -v "ag_win_target_cache:/cache/target-win" \
  -w /workspace \
  rust:1-trixie \
  bash -ec '
    # 若宿主机传入了可用代理则仅用于海外域名，所有国内镜像域名强制走本机直连
    if [ -n "${CANDIDATE_PROXY:-}" ]; then
      export HTTP_PROXY="${CANDIDATE_PROXY}"
      export HTTPS_PROXY="${CANDIDATE_PROXY}"
      export http_proxy="${CANDIDATE_PROXY}"
      export https_proxy="${CANDIDATE_PROXY}"
      export NO_PROXY="localhost,127.0.0.1,rsproxy.cn,npmmirror.com,aliyun.com,mirrors.aliyun.com,ustc.edu.cn,mirrors.ustc.edu.cn,tsinghua.edu.cn,pypi.tuna.tsinghua.edu.cn,mirrors.tuna.tsinghua.edu.cn,goproxy.cn"
      export no_proxy="${NO_PROXY}"
    fi

    # 保留 /var/cache/apt/archives 缓存卷中的 .deb 包，避免重复下载大体积组件 (如 libllvm19)
    rm -f /etc/apt/apt.conf.d/docker-clean
    cat > /etc/apt/apt.conf.d/99-mirror-retries <<EOF
Acquire::Retries "5";
Acquire::http::Timeout "25";
Acquire::https::Timeout "25";
Acquire::ForceIPv4 "true";
EOF

    NEED_MIRROR="true"
    if [ "${USE_MIRROR}" = "false" ] || [ "${USE_MIRROR}" = "0" ]; then
      NEED_MIRROR="false"
    fi

    apply_debian_mirror() {
      local mirror_host="$1"
      echo "    切换 Debian Trixie APT 软件源为: https://${mirror_host}/debian ..."
      if [ -f /etc/apt/sources.list.d/debian.sources ]; then
        cat > /etc/apt/sources.list.d/debian.sources <<EOF
Types: deb
URIs: https://${mirror_host}/debian
Suites: trixie trixie-updates
Components: main contrib non-free non-free-firmware
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg

Types: deb
URIs: https://${mirror_host}/debian-security
Suites: trixie-security
Components: main contrib non-free non-free-firmware
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg
EOF
      fi
      if [ -f /etc/apt/sources.list ]; then
        sed -i \
          -e "s|http://deb.debian.org/debian|https://${mirror_host}/debian|g" \
          -e "s|https://deb.debian.org/debian|https://${mirror_host}/debian|g" \
          -e "s|http://security.debian.org/debian-security|https://${mirror_host}/debian-security|g" \
          -e "s|https://security.debian.org/debian-security|https://${mirror_host}/debian-security|g" \
          /etc/apt/sources.list
      fi
    }

    if [ "${NEED_MIRROR}" = "true" ]; then
      echo "==> [1/4] 启用全链路中国高速镜像源 (阿里云/中科大 APT + rsproxy.cn + 国内 PyPI + goproxy.cn)..."
      mkdir -p /root/.cargo
      cat > /root/.cargo/config.toml <<EOF
[source.crates-io]
replace-with = "rsproxy-sparse"

[source.rsproxy]
registry = "https://rsproxy.cn/crates.io-index"

[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"

[registries.rsproxy]
index = "https://rsproxy.cn/crates.io-index"

[net]
git-fetch-with-cli = true
retry = 5

[http]
multiplexing = false
low-speed-limit = 1
timeout = 180
EOF
      export RUSTUP_DIST_SERVER="https://rsproxy.cn"
      export RUSTUP_UPDATE_ROOT="https://rsproxy.cn/rustup"
      export GOPROXY="https://goproxy.cn,direct"

      # 优先使用阿里云 BGP 镜像，若网络异常自动依次回退中科大、清华源
      APT_UPDATED=0
      for mhost in "mirrors.aliyun.com" "mirrors.ustc.edu.cn" "mirrors.tuna.tsinghua.edu.cn"; do
        apply_debian_mirror "${mhost}"
        if apt-get update; then
          APT_UPDATED=1
          break
        fi
        echo "    警告: ${mhost} 索引更新失败，尝试下一个国内镜像源..."
      done
      if [ "${APT_UPDATED}" -eq 0 ]; then
        echo "错误: 所有国内 Debian 镜像源均无法连接，请检查 Docker 网络设置。" >&2
        exit 1
      fi
    else
      echo "==> [1/4] 使用默认官方源执行 apt-get update..."
      apt-get update
    fi

    echo "==> [2/4] 安装交叉编译系统组件 (Clang/LLD/LLVM, CMake, Ninja, NASM, Go, pip3, NSIS 3.11)..."
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ca-certificates curl wget git unzip 7zip pkg-config build-essential \
      python3 python3-pip perl cmake ninja-build nasm golang-go clang lld llvm libclang-dev nodejs nsis

    if [ -d /usr/share/nsis/Include/Win ]; then
      (
        cd /usr/share/nsis/Include/Win
        [ -f Propkey.nsh ] && [ ! -f PropKey.nsh ] && ln -s Propkey.nsh PropKey.nsh || true
        [ -f PropKey.nsh ] && [ ! -f Propkey.nsh ] && ln -s PropKey.nsh Propkey.nsh || true
      )
    fi

    echo "==> [3/4] 准备 Rust Windows 目标 (x86_64-pc-windows-msvc) 与预编译 cargo-xwin..."
    rustup target add x86_64-pc-windows-msvc

    if [ -x /cache/target-win/bin/cargo-xwin ]; then
      ln -sf /cache/target-win/bin/cargo-xwin /usr/local/bin/cargo-xwin
    else
      INSTALLED_XWIN=0
      if [ "${NEED_MIRROR}" = "true" ]; then
        for pypi_url in \
          "https://mirrors.aliyun.com/pypi/simple/" \
          "https://pypi.tuna.tsinghua.edu.cn/simple"
        do
          echo "    正在通过国内 PyPI 镜像 (${pypi_url}) 安装预编译 cargo-xwin..."
          if pip3 install --break-system-packages --no-cache-dir -i "${pypi_url}" cargo-xwin; then
            INSTALLED_XWIN=1
            break
          fi
        done
      else
        if pip3 install --break-system-packages --no-cache-dir cargo-xwin; then
          INSTALLED_XWIN=1
        fi
      fi

      mkdir -p /cache/target-win/bin
      if [ "${INSTALLED_XWIN}" -eq 1 ]; then
        XWIN_BIN="$(command -v cargo-xwin)"
        cp -f "${XWIN_BIN}" /cache/target-win/bin/cargo-xwin
      else
        cargo install --locked cargo-xwin
        cp -f /usr/local/cargo/bin/cargo-xwin /cache/target-win/bin/cargo-xwin
      fi
    fi

    echo "==> [4/4] 开始交叉编译 Tauri Windows NSIS 安装包 (.exe)..."
    if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
      ./node_modules/.bin/tauri build \
        --runner cargo-xwin \
        --target x86_64-pc-windows-msvc \
        --bundles nsis \
        --config '\''{"build":{"beforeBuildCommand":""},"bundle":{"createUpdaterArtifacts":false}}'\''
    else
      ./node_modules/.bin/tauri build \
        --runner cargo-xwin \
        --target x86_64-pc-windows-msvc \
        --bundles nsis \
        --config '\''{"build":{"beforeBuildCommand":""}}'\''
    fi

    FOUND=0
    for exe in \
      /cache/target-win/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe \
      /workspace/src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe
    do
      if [ -f "${exe}" ]; then
        cp -f "${exe}" /workspace/dist-windows/
        cp -f "${exe}" /workspace/dist-windows/Antigravity-Manager-Setup.exe
        FOUND=1
      fi
    done

    if [ "${FOUND}" -eq 0 ]; then
      echo "错误: 未找到生成的 .exe 安装包" >&2
      exit 1
    fi
  '

echo ""
echo "==> Docker 打包成功！Windows 可安装 .exe 已输出到："
ls -lh "${OUT_DIR}"/*.exe
