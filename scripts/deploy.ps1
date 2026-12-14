#Requires -Version 7.4
param([switch]$DryRun)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

$total = [Diagnostics.Stopwatch]::StartNew()
$step = 0
$count = $DryRun ? 3 : 7
$interactive = $Host.UI.SupportsVirtualTerminal -and ![Console]::IsOutputRedirected -and
    !$env:CI -and !$env:NO_COLOR -and $env:TERM -ne 'dumb' -and [Console]::WindowWidth -ge 56
if ($interactive) {
    $gold = $PSStyle.Foreground.FromRgb(0xf8cc7a)
    $muted = $PSStyle.Foreground.FromRgb(0x9399ac)
    $green = $PSStyle.Foreground.FromRgb(0x72d6ad)
    $red = $PSStyle.Foreground.FromRgb(0xff807d)
    $bold = $PSStyle.Bold
    $reset = $PSStyle.Reset

    # Only the first cell moves. The command and its error handling stay on the main thread.
    $spinner = [PowerShell]::Create().AddScript({
        param($color, $reset)
        while ($true) {
            foreach ($frame in '⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏'.ToCharArray()) {
                [Console]::Write("`r  $color$frame$reset")
                Start-Sleep -Milliseconds 85
            }
        }
    }).AddArgument($gold).AddArgument($reset)
}

function Invoke-Step([string]$Label, [scriptblock]$Action) {
    $script:step++
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $ok = $false
    $line = "$muted$step/$count$reset  $Label"
    if ($interactive) {
        [Console]::Write("  ${gold}⠋$reset  $line")
        $null = $spinner.BeginInvoke()
    } else {
        [Console]::Write("  $line")
    }
    try {
        & $Action
        $ok = $true
    } finally {
        if ($interactive) { $spinner.Stop() }
        $elapsed = if ($timer.ElapsedMilliseconds -lt 1000) {
            "$($timer.ElapsedMilliseconds) ms"
        } else {
            '{0:N1} s' -f $timer.Elapsed.TotalSeconds
        }
        if ($interactive) {
            $mark = $ok ? "${green}✓" : "${red}×"
            $padding = ' ' * [Math]::Max(2, 32 - $Label.Length)
            [Console]::WriteLine("`r  $mark$reset  $line$padding$muted$elapsed$reset")
        } else {
            $result = $ok ? 'OK' : 'FALHA'
            [Console]::WriteLine(" - $result ($elapsed)")
        }
    }
}

function Invoke-Tool([string]$Program, [string[]]$Arguments) {
    # Keep native diagnostics out of the spinner, but preserve them if the tool fails.
    $PSNativeCommandUseErrorActionPreference = $false
    $lines = & $Program @Arguments 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "$Program saiu com código ${LASTEXITCODE}:`n$($lines -join "`n")"
    }
    $lines | Where-Object { $_ -is [string] }
}

function Assert-ReleaseCommit([string]$Commit) {
    if ((git branch --show-current) -ne 'main' -or (git rev-parse HEAD) -ne $Commit) {
        throw 'Publique a partir da main, sem trocar de commit durante o build.'
    }
    if (git status --porcelain) {
        throw 'Há alterações locais. Faça commit antes de publicar ou use make deploy-preview.'
    }
}

$originalEncoding = [Console]::OutputEncoding
try {
    # Make can inherit a legacy Windows console code page that cannot display Braille.
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $origin = git remote get-url origin
    if ($origin -notmatch '^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([\w.-]+/[\w.-]+?)(?:\.git)?/?$') {
        throw 'O remoto origin precisa apontar para um repositório do github.com.'
    }
    $repo = $Matches[1]
    $commit = git rev-parse HEAD
    $metadata = Invoke-Tool cargo @('metadata', '--locked', '--no-deps', '--format-version', '1') | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'phoenix-print').version
    if (!$version) { throw 'Pacote phoenix-print não encontrado no Cargo.toml.' }
    $tag = "v$version"
    $asset = "dist/Phoenix Print Installer $tag.exe"
    $release = @('release', 'create', $tag, $asset, '--repo', "github.com/$repo",
                 '--target', $commit, '--title', "Phoenix Print $tag", '--generate-notes')
    $mode = $DryRun ? 'Prévia' : 'Deploy'
    if ($version -match '^[0-9]+\.[0-9]+\.[0-9]+-') {
        $release += '--prerelease'
        $mode += ' de pré-release'
    }

    Write-Host "`n  ${gold}╭─  ─╮  ${bold}Phoenix Print$reset  ${muted}/  $mode$reset"
    Write-Host "  $gold  ✦     $reset$repo"
    Write-Host "  ${gold}╰─  ─╯  $tag  ${muted}·  $($commit.Substring(0, 7))$reset`n"

    if (!$DryRun) {
        Invoke-Step 'Verificar acesso ao GitHub' {
            Assert-ReleaseCommit $commit
            Invoke-Tool gh @('auth', 'status', '--hostname', 'github.com', '--active') | Out-Null
        }
    }
    Invoke-Step 'Compilar em release' {
        Invoke-Tool make @('-s', '--no-print-directory', 'release') | Out-Null
    }
    Invoke-Step 'Gerar instalador' {
        Invoke-Tool make @('-s', '--no-print-directory', 'installer') | Out-Null
    }
    $file = Invoke-Step 'Conferir versão do instalador' {
        $installer = Get-Item -LiteralPath $asset
        if ($installer.VersionInfo.ProductVersion.Trim() -ne $version) {
            throw "O instalador não corresponde à versão $version do Cargo.toml."
        }
        $installer
    }
    $size = '{0:N2} MiB' -f ($file.Length / 1MB)
    Write-Host "       $muted$asset  ·  $size$reset"

    if ($DryRun) {
        $arguments = foreach ($arg in $release) {
            if ($arg -match '\s') { "`"$arg`"" } else { $arg }
        }
        $command = "gh $($arguments -join ' ')"
        if (![Console]::IsOutputRedirected -and $command.Length + 2 -ge [Console]::WindowWidth) {
            $command = $command.Replace(' --', " ```n    --")
        }
        Write-Host "`n  $muted$command$reset"
        $summary = 'Prévia concluída. Nada foi publicado.'
    } else {
        $ref = "refs/tags/$tag"
        Invoke-Step 'Conferir main e tag' {
            Assert-ReleaseCommit $commit
            $remote = Invoke-Tool git @('ls-remote', '--refs', 'origin', 'refs/heads/main', $ref)
            if ($remote -notcontains "$commit`trefs/heads/main") {
                throw 'A main local difere de origin/main. Sincronize os commits antes de publicar.'
            }
            if ((git tag --list $tag) -or ($remote -match "`trefs/tags/")) {
                throw "A tag $tag já existe. Use uma nova versão no Cargo.toml."
            }
        }
        $url = Invoke-Step 'Publicar release no GitHub' { Invoke-Tool gh $release }
        Write-Host "       $gold$url$reset"
        Invoke-Step 'Sincronizar tag local' {
            Invoke-Tool git @('fetch', '--no-tags', 'origin', "${ref}:${ref}") | Out-Null
        }
        $summary = "Release $tag publicada."
    }
    $duration = '{0:N1} s' -f $total.Elapsed.TotalSeconds
    Write-Host "`n  $green$bold$summary$reset  $muted$duration$reset`n"
} catch {
    [Console]::Error.WriteLine("`n  ${red}Falha:$reset $($_.Exception.Message)")
    exit 1
} finally {
    if ($interactive) { $spinner.Dispose() }
    [Console]::OutputEncoding = $originalEncoding
}
