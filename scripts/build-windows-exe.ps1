# Windows 原生一键打包脚本（产出可直接安装并运行的 NSIS .exe 安装包）
# 用法（在 Windows PowerShell 中于项目根目录执行）：
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows-exe.ps1

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $RepoRoot

Write-Host "==> [1/4] 检查构建工具链 (Node.js / npm / cargo)..." -ForegroundColor Cyan
foreach ($cmd in @("node", "npm", "cargo")) {
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
        throw "未检测到 $cmd，请先安装 Node.js (>=20) 与 Rust (x86_64-pc-windows-msvc) + Visual Studio C++ Build Tools。"
    }
}

if (-not (Test-Path "node_modules")) {
    Write-Host "==> [2/4] 安装前端依赖 (npm install --legacy-peer-deps)..." -ForegroundColor Cyan
    npm install --legacy-peer-deps
} else {
    Write-Host "==> [2/4] 已检测到 node_modules，跳过依赖安装。" -ForegroundColor Green
}

Write-Host "==> [3/4] 开始编译前端与 Tauri Windows NSIS 安装包 (.exe)..." -ForegroundColor Cyan
if ([string]::IsNullOrWhiteSpace($env:TAURI_SIGNING_PRIVATE_KEY)) {
    Write-Host "    未配置 TAURI_SIGNING_PRIVATE_KEY，已自动关闭 updater 签名产物以保证本地构建成功。" -ForegroundColor Yellow
    $overrideConfig = '{"bundle":{"createUpdaterArtifacts":false}}'
    npm run tauri build -- --bundles nsis --config $overrideConfig
} else {
    npm run tauri build -- --bundles nsis
}

Write-Host "==> [4/4] 收集可安装 .exe 产物..." -ForegroundColor Cyan
$OutDir = Join-Path $RepoRoot "dist-windows"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$ExeFiles = Get-ChildItem -Path "src-tauri/target/release/bundle/nsis/*.exe" -ErrorAction SilentlyContinue
if (-not $ExeFiles -or $ExeFiles.Count -eq 0) {
    $ExeFiles = Get-ChildItem -Path "src-tauri/target/*/release/bundle/nsis/*.exe" -ErrorAction SilentlyContinue
}

if (-not $ExeFiles -or $ExeFiles.Count -eq 0) {
    throw "未找到生成的 NSIS .exe 安装包，请检查上方编译日志。"
}

foreach ($f in $ExeFiles) {
    Copy-Item -Path $f.FullName -Destination $OutDir -Force
    $SetupAlias = Join-Path $OutDir "Antigravity-Manager-Setup.exe"
    Copy-Item -Path $f.FullName -Destination $SetupAlias -Force
    Write-Host "构建完成！安装包已输出至：" -ForegroundColor Green
    Write-Host "  - $(Join-Path $OutDir $f.Name)" -ForegroundColor Green
    Write-Host "  - $SetupAlias" -ForegroundColor Green
}
