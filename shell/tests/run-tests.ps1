$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$outDir = Join-Path $env:TEMP 'win12-cpp-tests'
$compiler = 'C:\msys64\ucrt64\bin\g++.exe'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

function Build-And-Run([string]$name, [string[]]$sources, [string[]]$libraries = @()) {
    $exe = Join-Path $outDir ($name + '.exe')
    & $compiler -std=c++17 -O2 -Wall -static -s -I $repo -o $exe @sources @libraries
    if ($LASTEXITCODE -ne 0) { throw "Kompilasi gagal: $name" }
    & $exe
    if ($LASTEXITCODE -ne 0) { throw "Uji gagal: $name" }
}

Build-And-Run 'w12start_lists_test' @((Join-Path $PSScriptRoot 'w12start_lists_test.cpp'))
Build-And-Run 'w12ui_logic_test' @((Join-Path $PSScriptRoot 'w12ui_logic_test.cpp'))
Build-And-Run 'w12search_test' @((Join-Path $PSScriptRoot 'w12search_test.cpp'), (Join-Path $repo 'w12search.cpp')) @('-luser32')
Build-And-Run 'w12nl_json_test' @((Join-Path $PSScriptRoot 'w12nl_json_test.cpp'), (Join-Path $repo 'w12nl_json.cpp'))
Build-And-Run 'w12tasks_logic_test' @((Join-Path $PSScriptRoot 'w12tasks_logic_test.cpp'))
Build-And-Run 'w12gesture_logic_test' @((Join-Path $PSScriptRoot 'w12gesture_logic_test.cpp'))
Build-And-Run 'w12files_test' @((Join-Path $PSScriptRoot 'w12files_test.cpp'), (Join-Path $repo 'w12files.cpp'), (Join-Path $repo 'w12search.cpp')) @('-luser32')
Build-And-Run 'w12query_test' @((Join-Path $PSScriptRoot 'w12query_test.cpp'), (Join-Path $repo 'w12query.cpp'))
Build-And-Run 'w12diag_logic_test' @((Join-Path $PSScriptRoot 'w12diag_logic_test.cpp'))
Build-And-Run 'w12lazy_test' @((Join-Path $PSScriptRoot 'w12lazy_test.cpp'))
Build-And-Run 'w12stophosts_test' @((Join-Path $PSScriptRoot 'w12stophosts_test.cpp'))
Build-And-Run 'w12dock_logic_test' @((Join-Path $PSScriptRoot 'w12dock_logic_test.cpp'))
Build-And-Run 'w12fm_logic_test' @((Join-Path $PSScriptRoot 'w12fm_logic_test.cpp'))
Build-And-Run 'w12cal_logic_test' @((Join-Path $PSScriptRoot 'w12cal_logic_test.cpp'))
