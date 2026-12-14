#Requires -Version 7.4
param([switch]$DryRun)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

function Assert-ReleaseCommit([string]$Commit) {
    if ((git branch --show-current) -ne 'main' -or (git rev-parse HEAD) -ne $Commit) {
        throw 'Publique a partir da main, sem trocar de commit durante o build.'
    }
    if (git status --porcelain) {
        throw 'Há alterações locais. Faça commit antes de publicar ou use make deploy-preview.'
    }
}

$origin = git remote get-url origin
if ($origin -notmatch '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([\w.-]+/[\w.-]+?)(?:\.git)?/?$') {
    throw 'O remoto origin precisa apontar para um repositório do github.com.'
}
$repo = $Matches[1]
$commit = git rev-parse HEAD
if (!$DryRun) {
    Assert-ReleaseCommit $commit
    gh auth status --hostname github.com --active | Out-Null
}

$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'phoenix-print').version
if (!$version) { throw 'Pacote phoenix-print não encontrado no Cargo.toml.' }
$tag = "v$version"
$asset = "dist/Phoenix Print Installer $tag.exe"
$release = @('release', 'create', $tag, $asset, '--repo', "github.com/$repo",
             '--target', $commit, '--title', "Phoenix Print $tag", '--generate-notes')
if ($version -match '^[0-9]+\.[0-9]+\.[0-9]+-') { $release += '--prerelease' }

make dist
if ((Get-Item -LiteralPath $asset).VersionInfo.ProductVersion.Trim() -ne $version) {
    throw "O instalador não corresponde à versão $version do Cargo.toml."
}
if ($DryRun) {
    $arguments = foreach ($arg in $release) {
        if ($arg -match '\s') { "`"$arg`"" } else { $arg }
    }
    Write-Host "Simulação, sem publicar: gh $($arguments -join ' ')"
    return
}

Assert-ReleaseCommit $commit
$ref = "refs/tags/$tag"
$remote = git ls-remote --refs origin refs/heads/main $ref
if ($remote -notcontains "$commit`trefs/heads/main") {
    throw 'A main local difere de origin/main. Sincronize os commits antes de publicar.'
}
if ((git tag --list $tag) -or ($remote -match "`trefs/tags/")) {
    throw "A tag $tag já existe. Use uma nova versão no Cargo.toml."
}

# With an asset, gh uploads to a draft before publishing and creating the tag at --target.
gh @release
git fetch --no-tags origin "${ref}:${ref}"
