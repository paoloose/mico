# Verifies that the staged Windows app can load its bundled lilv and discover an LV2 bundle.
param([Parameter(Mandatory)][string]$AppDir)
$ErrorActionPreference = 'Stop'

$fxHost = Join-Path $AppDir 'mico-fx-host.exe'
$lilv = Join-Path $AppDir 'lilv-0.dll'
if (-not (Test-Path -LiteralPath $fxHost -PathType Leaf)) { throw "Missing effects host: $fxHost" }
if (-not (Test-Path -LiteralPath $lilv -PathType Leaf)) { throw "Missing bundled LV2 runtime: $lilv" }
if ((Get-Item -LiteralPath $lilv).Length -lt 100KB) { throw "Bundled LV2 runtime is unexpectedly small: $lilv" }

foreach ($effect in 'input-sensitivity','compressor','delay','voice','eq','noise') {
    $plugin = Join-Path $AppDir "plugins/mico-$effect.clap"
    $scan = & $fxHost --scan-file clap $plugin | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $scan.Ok.reference -notcontains "clap:site.paoloose.apps.mico.$effect" -or $scan.Ok[0].unsupported) {
        throw "Bundled effect failed to scan: $effect"
    }
}
$root = Join-Path $env:TEMP "mico-lilv-package-check-$PID"
$bundle = Join-Path $root 'mico-installer-probe.lv2'
$previousPath = $env:MICO_PLUGIN_PATH
try {
    New-Item -ItemType Directory -Force $bundle | Out-Null
    @'
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:mico:installer:lv2-probe> a lv2:Plugin ;
    lv2:binary <probe.dll> ;
    rdfs:seeAlso <probe.ttl> .
'@ | Set-Content (Join-Path $bundle 'manifest.ttl') -Encoding ascii
    @'
@prefix doap: <http://usefulinc.com/ns/doap#> .
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
<urn:mico:installer:lv2-probe> a lv2:Plugin ;
    doap:name "Mico Installer LV2 Probe" ;
    lv2:port [ a lv2:InputPort, lv2:AudioPort ; lv2:index 0 ; lv2:name "Input" ; lv2:symbol "in" ],
             [ a lv2:OutputPort, lv2:AudioPort ; lv2:index 1 ; lv2:name "Output" ; lv2:symbol "out" ] .
'@ | Set-Content (Join-Path $bundle 'probe.ttl') -Encoding ascii

    $env:MICO_PLUGIN_PATH = $root
    $json = & $fxHost --scan
    if ($LASTEXITCODE -ne 0) { throw "Staged mico-fx-host --scan exited with $LASTEXITCODE" }
    $catalog = ($json -join "`n") | ConvertFrom-Json
    if (-not ($catalog.plugins | Where-Object { $_.reference -eq 'lv2:urn:mico:installer:lv2-probe' })) {
        throw 'The staged effects host could not discover the LV2 probe using the bundled lilv runtime.'
    }
    Write-Output 'Bundled lilv runtime loaded and discovered the LV2 probe.'
} finally {
    if ($null -eq $previousPath) { Remove-Item Env:MICO_PLUGIN_PATH -ErrorAction SilentlyContinue }
    else { $env:MICO_PLUGIN_PATH = $previousPath }
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
