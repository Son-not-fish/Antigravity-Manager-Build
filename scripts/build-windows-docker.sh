#!/usr/bin/env bash
# 使用 Docker 容器一键极速打包 Windows x64 可安装 .exe (NSIS Installer)
# 特性：全链路国内源 + 本地编译环境镜像固化（免重复 apt-get）+ 极速并行编译模式 (FAST_BUILD=1)
# 用法：
#   bash scripts/build-windows-docker.sh
#   FAST_BUILD=0 bash scripts/build-windows-docker.sh       # 如需极限体积优化 (慢 2~3 倍)
#   REBUILD_IMAGE=1 bash scripts/build-windows-docker.sh    # 强制重建基础编译镜像

set -eo pipefail

SCRIPT_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
REPO_ROOT="$(cd "$(dirname "${SCRIPT_PATH}")/.." && pwd)"
cd "${REPO_ROOT}"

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
  echo "错误: 未检测到 docker 命令。请先在 Mac 上安装并启动 Docker Desktop 或 OrbStack。" >&2
  exit 1
fi

if ! docker info >/dev/null 2>&1; then
  echo "错误: Docker 守护进程未运行，请先打开 Docker Desktop 或 OrbStack 应用，等待启动完成后重试。" >&2
  exit 1
fi

# 检查 Docker 虚拟机分配的 CPU 与内存，避免默认 2 核/2GB 导致编译极慢
DOCKER_CPUS="$(docker info --format '{{.NCPU}}' 2>/dev/null || echo 0)"
DOCKER_MEM_BYTES="$(docker info --format '{{.MemTotal}}' 2>/dev/null || echo 0)"
DOCKER_MEM_GB="$(( DOCKER_MEM_BYTES / 1024 / 1024 / 1024 ))"
echo "==> 当前 Docker 可用资源: ${DOCKER_CPUS} 核 CPU / 约 ${DOCKER_MEM_GB} GB 内存"
if [ "${DOCKER_CPUS}" -gt 0 ] && [ "${DOCKER_CPUS}" -lt 4 ]; then
  echo "⚠️ 提示: Docker 当前仅分配了 ${DOCKER_CPUS} 核 CPU，建议在 Docker Desktop -> Settings -> Resources 将 CPU 调至 6~8 核、Memory 调至 6~8 GB，编译速度可快 3 倍以上！"
fi

OUT_DIR="${REPO_ROOT}/dist-windows"
mkdir -p "${OUT_DIR}"

PLATFORM_ARGS=""
if [ -n "${DOCKER_PLATFORM:-}" ]; then
  PLATFORM_ARGS="--platform=${DOCKER_PLATFORM}"
fi

USE_MIRROR_VAL="${USE_MIRROR:-true}"
FAST_BUILD_VAL="${FAST_BUILD:-1}"
BUILDER_IMAGE="ag-win-cross-builder:trixie-cn-v1"

RAW_HOST_PROXY="${HTTPS_PROXY:-${https_proxy:-${HTTP_PROXY:-${http_proxy:-}}}}"
DOCKER_HOST_PROXY=""
if [ -n "${RAW_HOST_PROXY}" ]; then
  DOCKER_HOST_PROXY="$(printf '%s' "${RAW_HOST_PROXY}" | sed -e 's#127\.0\.0\.1#host.docker.internal#g' -e 's#localhost#host.docker.internal#g')"
fi

# ============================================================================
# 阶段 0: 固化可复用的本地交叉编译镜像（只装一次 apt / rustup / cargo-xwin，后续 0 秒启动）
# ============================================================================
if [ "${REBUILD_IMAGE:-0}" = "1" ] || ! docker image inspect "${BUILDER_IMAGE}" >/dev/null 2>&1; then
  echo "==> [初始化] 首次构建并固化本地交叉编译环境镜像 (${BUILDER_IMAGE})，后续打包将直接秒启动无需重复安装..."
  TEMP_CONTAINER="ag_win_builder_init_$$"
  docker rm -f "${TEMP_CONTAINER}" >/dev/null 2>&1 || true

  docker run \
    --name "${TEMP_CONTAINER}" \
    ${PLATFORM_ARGS} \
    --add-host=host.docker.internal:host-gateway \
    -e "USE_MIRROR=${USE_MIRROR_VAL}" \
    -e "CANDIDATE_PROXY=${DOCKER_HOST_PROXY}" \
    -v "ag_win_apt_cache:/var/cache/apt/archives" \
    rust:1-trixie \
    bash -ec '
      if [ -n "${CANDIDATE_PROXY:-}" ]; then
        export HTTP_PROXY="${CANDIDATE_PROXY}"
        export HTTPS_PROXY="${CANDIDATE_PROXY}"
        export http_proxy="${CANDIDATE_PROXY}"
        export https_proxy="${CANDIDATE_PROXY}"
        export NO_PROXY="localhost,127.0.0.1,rsproxy.cn,npmmirror.com,aliyun.com,mirrors.aliyun.com,ustc.edu.cn,mirrors.ustc.edu.cn,tsinghua.edu.cn,pypi.tuna.tsinghua.edu.cn,mirrors.tuna.tsinghua.edu.cn,goproxy.cn"
        export no_proxy="${NO_PROXY}"
      fi

      rm -f /etc/apt/apt.conf.d/docker-clean
      cat > /etc/apt/apt.conf.d/99-mirror-retries <<EOF
Acquire::Retries "5";
Acquire::http::Timeout "25";
Acquire::https::Timeout "25";
Acquire::ForceIPv4 "true";
EOF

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

      if [ "${USE_MIRROR}" != "false" ] && [ "${USE_MIRROR}" != "0" ]; then
        export RUSTUP_DIST_SERVER="https://rsproxy.cn"
        export RUSTUP_UPDATE_ROOT="https://rsproxy.cn/rustup"
        APT_UPDATED=0
        for mhost in "mirrors.aliyun.com" "mirrors.ustc.edu.cn" "mirrors.tuna.tsinghua.edu.cn"; do
          apply_debian_mirror "${mhost}"
          if apt-get update; then
            APT_UPDATED=1
            break
          fi
        done
        if [ "${APT_UPDATED}" -eq 0 ]; then
          echo "错误: 国内 Debian 镜像源均无法连接" >&2
          exit 1
        fi
      else
        apt-get update
      fi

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

      rustup target add x86_64-pc-windows-msvc

      INSTALLED_XWIN=0
      if [ "${USE_MIRROR}" != "false" ] && [ "${USE_MIRROR}" != "0" ]; then
        for pypi_url in "https://mirrors.aliyun.com/pypi/simple/" "https://pypi.tuna.tsinghua.edu.cn/simple"; do
          if pip3 install --break-system-packages --no-cache-dir -i "${pypi_url}" cargo-xwin; then
            INSTALLED_XWIN=1
            break
          fi
        done
      fi
      if [ "${INSTALLED_XWIN}" -eq 0 ]; then
        pip3 install --break-system-packages --no-cache-dir cargo-xwin
      fi
    '

  docker commit "${TEMP_CONTAINER}" "${BUILDER_IMAGE}" >/dev/null
  docker rm -f "${TEMP_CONTAINER}" >/dev/null 2>&1 || true
  echo "==> 本地交叉编译镜像 ${BUILDER_IMAGE} 已固化完成！"
fi

# ============================================================================
# 阶段 1/2: 构建前端静态产物 (dist/)
# ============================================================================
echo "==> [阶段 1/2] 构建前端静态资源 (dist/)..."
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
      npm install --legacy-peer-deps --no-audit --no-fund
    else
      echo "    已命中 node_modules 缓存卷，跳过 npm install。"
    fi
    npm run build
  '

# ============================================================================
# 阶段 2/2: 极速交叉编译 Windows x64 NSIS 安装包 (.exe)
# ============================================================================
echo "==> [阶段 2/2] 使用固化镜像极速编译 Windows x64 NSIS 安装包 (.exe)..."
docker run --rm \
  ${PLATFORM_ARGS} \
  --add-host=host.docker.internal:host-gateway \
  -e "USE_MIRROR=${USE_MIRROR_VAL}" \
  -e "FAST_BUILD=${FAST_BUILD_VAL}" \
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
  -e "XWIN_CACHE_DIR=/root/.cache/cargo-xwin/xwin" \
  -e "_CL_=-Wno-error" \
  -v "${REPO_ROOT}:/workspace" \
  -v "ag_win_node_modules:/workspace/node_modules" \
  -v "ag_win_cargo_registry:/usr/local/cargo/registry" \
  -v "ag_win_cargo_git:/usr/local/cargo/git" \
  -v "ag_win_xwin_cache:/root/.cache/cargo-xwin" \
  -v "ag_win_tauri_cache:/root/.cache/tauri" \
  -v "ag_win_target_cache:/cache/target-win" \
  -w /workspace \
  "${BUILDER_IMAGE}" \
  bash -ec '
    if [ -n "${CANDIDATE_PROXY:-}" ]; then
      export HTTP_PROXY="${CANDIDATE_PROXY}"
      export HTTPS_PROXY="${CANDIDATE_PROXY}"
      export http_proxy="${CANDIDATE_PROXY}"
      export https_proxy="${CANDIDATE_PROXY}"
      export NO_PROXY="localhost,127.0.0.1,rsproxy.cn,npmmirror.com,aliyun.com,mirrors.aliyun.com,ustc.edu.cn,mirrors.ustc.edu.cn,tsinghua.edu.cn,pypi.tuna.tsinghua.edu.cn,mirrors.tuna.tsinghua.edu.cn,goproxy.cn,microsoft.com,visualstudio.microsoft.com,aka.ms"
      export no_proxy="${NO_PROXY}"
    fi

    if [ "${USE_MIRROR}" != "false" ] && [ "${USE_MIRROR}" != "0" ]; then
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
      export GOPROXY="https://goproxy.cn,direct"
    fi

    NSIS_COMPRESSION="lzma"
    if [ "${FAST_BUILD}" = "1" ] || [ "${FAST_BUILD}" = "true" ]; then
      echo "==> 已开启极速编译模式 (FAST_BUILD=1: 并行 Codegen + 增量缓存 + 仅编译桌面主程序 + 快速 zlib 打包)..."
      export CARGO_PROFILE_RELEASE_OPT_LEVEL=2
      export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256
      export CARGO_PROFILE_RELEASE_LTO=false
      export CARGO_PROFILE_RELEASE_INCREMENTAL=true
      export CARGO_PROFILE_RELEASE_DEBUG=0
      export CARGO_PROFILE_RELEASE_STRIP=none
      NSIS_COMPRESSION="zlib"
    fi

    if [ ! -d "/root/.cache/cargo-xwin/xwin/splat" ]; then
      echo "==> 首次下载并解压 Windows MSVC SDK 头文件与库（缓存后下次无需再下）..."
      cargo xwin cache --xwin-arch x86_64 --xwin-cache-dir /root/.cache/cargo-xwin/xwin
    fi

    echo "==> 开始编译桌面主程序 (antigravity-tools) 并封装 NSIS 安装包..."
    if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
      TAURI_CONF_OVERRIDE="{\"build\":{\"beforeBuildCommand\":\"\"},\"bundle\":{\"createUpdaterArtifacts\":false,\"windows\":{\"nsis\":{\"compression\":\"${NSIS_COMPRESSION}\"}}}}"
    else
      TAURI_CONF_OVERRIDE="{\"build\":{\"beforeBuildCommand\":\"\"},\"bundle\":{\"windows\":{\"nsis\":{\"compression\":\"${NSIS_COMPRESSION}\"}}}}"
    fi

    ./node_modules/.bin/tauri build \
      --runner cargo-xwin \
      --target x86_64-pc-windows-msvc \
      --bundles nsis \
      --config "${TAURI_CONF_OVERRIDE}" \
      -- --bin antigravity-tools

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
