# Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
# SPDX-License-Identifier: AGPL-3.0-only
# See LICENSE for terms and warranty disclaimer.
param([switch]$Run)
$ErrorActionPreference = 'Stop'
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
if (-not [IO.Path]::IsPathRooted($target)) { $target = Join-Path $PSScriptRoot $target }
$exe = Join-Path $target 'release\workbuddy-manager.exe'
if (-not (Test-Path -LiteralPath $exe)) { & (Join-Path $PSScriptRoot 'build.ps1') }
if ($Run) { Start-Process -FilePath $exe } else { Write-Output $exe }
