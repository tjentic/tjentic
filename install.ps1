# Install tj with Cargo, from main by default, a checkout's folder, or one commit, and leave it
# the one tj on PATH. It needs Git and the MSVC build tools.
#
#   .\install.ps1                      follow main
#   .\install.ps1 -Branch NAME         follow another branch
#   .\install.ps1 -Commit COMMIT       pin one commit, all 40 digits
#   .\install.ps1 -Path FOLDER         build a checkout as it is
#   .\install.ps1 -Repository URL      install from another clone of the repository
#
# Windows can't replace a running tj, so close every tj first. tj doesn't update itself on
# Windows: run this again to update it.
[CmdletBinding()]
param(
    [string] $Repository = 'https://github.com/tjentic/tjentic.git',
    [string] $Branch = 'main',
    [string] $Commit = '',
    [string] $Path = ''
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail([string] $Message) {
    [Console]::Error.WriteLine("install.ps1: $Message")
    exit 1
}

# Run a native command, failing when it does.
function Invoke([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { Fail "$Program $($Arguments -join ' ') failed with exit code $LASTEXITCODE" }
}

# What a native command prints, without its errors. Windows PowerShell 5.1 turns a redirected
# native error line into a terminating error under 'Stop', so here it only continues.
function Quietly([scriptblock] $Command) {
    $ErrorActionPreference = 'Continue'
    & $Command 2>$null
}

# Cargo would print a login in the URL and keep it in its record, so only an SSH user name may be
# there.
if ($Repository -match '^([^:/?#]+)://([^/?#]*)@' -and -not ($Matches[1] -in 'ssh', 'git+ssh', 'ssh+git' -and -not $Matches[2].Contains(':'))) {
    Fail "the -Repository URL holds a credential; give the URL without it, and keep the login in a Git credential helper"
}
# A password may hold an unencoded /, ? or #, which ends the address before its @, so neither this
# script nor Git shows a URL with an @ after its address.
$hidden = if ($Repository -match '^[^:/?#]+://[^/?#]*[/?#].*@') {
    'the -Repository URL, not shown since it may hold a credential'
} else { '' }
# Git fetches a commit only by its full ID.
if ($Commit -and $Commit -notmatch '^[0-9a-f]{40}$') {
    Fail "-Commit needs the full 40-digit commit; git rev-parse prints it from a short one in a clone"
}
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Fail "git isn't on PATH" }

# The variables this script sets go back as they were when it ends, since it runs in the
# caller's PowerShell, where a later cargo or git would otherwise see them.
$saved = @{}
foreach ($name in 'CARGO_TARGET_DIR', 'GIT_TERMINAL_PROMPT', 'TJ_EXPECTED_COMMIT', 'CARGO_HOME', 'Path') {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
try {
    # Without the MSVC build tools, rustc can't link, and the C compiler can't build SQLite.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $tools = if (Test-Path $vswhere) {
        & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    }
    if (-not $tools) {
        Fail ('the MSVC build tools are missing. Install them with: winget install --id ' +
            'Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add ' +
            'Microsoft.VisualStudio.Workload.VCTools --includeRecommended"')
    }

    # The build stays under TJ's cache folder, where a later build reuses its dependencies.
    if (-not $env:LOCALAPPDATA) { Fail "LOCALAPPDATA isn't set" }
    $build = Join-Path $env:LOCALAPPDATA 'tjentic\cache\build'
    $env:CARGO_TARGET_DIR = Join-Path $build 'target'
    $env:GIT_TERMINAL_PROMPT = '0'
    New-Item -ItemType Directory -Force -Path $env:CARGO_TARGET_DIR | Out-Null

    # The files the build reads its toolchain from: the checkout's, or the fetched commit's.
    if ($Path) {
        $Path = (Resolve-Path $Path).Path
        if (-not (Test-Path (Join-Path $Path 'Cargo.toml'))) { Fail "$Path isn't a checkout of tjentic" }
        $expected = (git -C $Path rev-parse HEAD)
        if ($LASTEXITCODE -ne 0) { Fail "$Path isn't a Git checkout" }
        function Show([string] $Name) {
            $file = Join-Path $Path $Name
            if (Test-Path $file) { Get-Content -Raw $file }
        }
    } else {
        # A fresh repository, so a fetch that was stopped leaves no lock in the way, named with
        # --git-dir, since safe.bareRepository=explicit refuses one found from its folder.
        $source = Join-Path $build 'source.git'
        if (Test-Path $source) { Remove-Item -Recurse -Force $source }
        Invoke git @('init', '--quiet', '--bare', '--template=', $source)
        $wanted = if ($Commit) { $Commit } else { "refs/heads/$Branch" }
        $fetch = @("--git-dir=$source", 'fetch', '--quiet', '--depth=1', '--no-tags', '--', $Repository, $wanted)
        if ($hidden) {
            Quietly { git @fetch } | Out-Null
            if ($LASTEXITCODE -ne 0) { Fail "can't fetch $wanted from $hidden" }
        } else {
            Invoke git $fetch
        }
        $expected = (git "--git-dir=$source" rev-parse FETCH_HEAD)
        function Show([string] $Name) {
            $text = Quietly { git "--git-dir=$source" show "FETCH_HEAD:$Name" }
            if ($LASTEXITCODE -eq 0) { $text -join "`n" }
        }
    }
    $channel = if ((Show 'rust-toolchain.toml') -match '(?m)^channel *= *"([^"]+)"') { $Matches[1] } else { '' }
    $minimum = if ((Show 'Cargo.toml') -match '(?m)^rust-version *= *"([^"]+)"') { $Matches[1] } else { '' }

    # The toolchain the source pins, through rustup, or any Cargo at or above its rust-version. With
    # neither, rustup is installed with its minimal profile.
    if (-not $env:CARGO_HOME) { $env:CARGO_HOME = Join-Path $HOME '.cargo' }
    $bin = Join-Path $env:CARGO_HOME 'bin'
    $env:Path = "$bin;$env:Path"
    if (-not (Get-Command rustup -ErrorAction SilentlyContinue) -and -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Write-Host "install.ps1: installing rustup's minimal profile"
        $init = Join-Path $build 'rustup-init.exe'
        Invoke-WebRequest -UseBasicParsing -Uri 'https://win.rustup.rs/x86_64' -OutFile $init
        Invoke $init @('-y', '--quiet', '--profile', 'minimal', '--default-toolchain', 'none')
    }
    # Through rustup run, since only rustup's own cargo reads +channel, and another may come first.
    $cargo = @('cargo')
    if ((Get-Command rustup -ErrorAction SilentlyContinue) -and $channel) {
        Invoke rustup @('toolchain', 'install', $channel, '--profile', 'minimal')
        $cargo = @('rustup', 'run', $channel, 'cargo')
    } elseif (Get-Command cargo -ErrorAction SilentlyContinue) {
        if ($minimum) {
            $have = [version]((cargo --version) -replace '^cargo ([0-9.]+).*', '$1')
            if ($have -lt [version]$minimum) { Fail "cargo $have is older than $minimum, which tj needs; install rustup from https://rustup.rs" }
        }
    } else {
        Fail "cargo isn't on PATH"
    }

    # --locked builds exactly the dependencies CI tested.
    $from = if ($Path) { @('--path', $Path) }
        elseif ($Commit) { @('--git', $Repository, '--rev', $expected) }
        else { @('--git', $Repository, '--branch', $Branch) }
    # The build reads its commit from Git; this makes Cargo read it again in a shared target folder.
    $env:TJ_EXPECTED_COMMIT = $expected
    # The root named, so Cargo's own install.root setting can't put tj where this script doesn't look.
    $root = if ($env:CARGO_INSTALL_ROOT) { $env:CARGO_INSTALL_ROOT } else { $env:CARGO_HOME }
    Invoke $cargo[0] (@($cargo | Select-Object -Skip 1) + @('install', '--locked', '--force', '--root', $root) + $from + @('tj'))

    $bin = Join-Path $root 'bin'
    $tj = Join-Path $bin 'tj.exe'
    $built = & $tj --version
    if ($LASTEXITCODE -ne 0) { Fail "$tj doesn't run" }
    if (-not $Path -and -not $Commit) {
        # The branch can move between the fetch and Cargo's own; its record names what it built.
        $record = Get-Content -Raw (Join-Path $root '.crates2.json')
        # The commit is the 40 digits after the key's last #, since a branch name may hold a #, and
        # a key has no spaces after its version, so the match stays inside it.
        if ($record -match '"tj [^ ]* \(git\+[^ ]*#([0-9a-f]{40})\)"') { $expected = $Matches[1] }
        else { Fail "$(Join-Path $root '.crates2.json') names no commit for tj" }
    }
    if (($built -split ' ')[-1] -ne $expected) { Fail "$tj --version printed '$built', not the commit it was built from, $expected" }

    # Cargo's bin folder on PATH for new shells too. The user's Path is read and written as it
    # is stored, so entries such as %JAVA_HOME%\bin keep following their variable.
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $userPath = [string] $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $entries = @($userPath -split ';' | Where-Object { $_ })
        if ($entries -notcontains $bin) {
            $key.SetValue('Path', ((@($bin) + $entries) -join ';'), 'ExpandString')
            # Tell Explorer, as setting it through Environment would, so new shells see it.
            Add-Type -Namespace TJentic -Name Broadcast -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Auto)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
            $result = [UIntPtr]::Zero
            [void][TJentic.Broadcast]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
        }
    } finally {
        $key.Close()
    }

    # The Python tj, which uv installed, goes once the new one runs.
    if ((Get-Command uv -ErrorAction SilentlyContinue) -and ((Quietly { uv tool list }) -match '^tjentic ')) {
        Write-Host 'install.ps1: uninstalling the Python tj that uv installed'
        Invoke uv @('tool', 'uninstall', 'tjentic')
    }
    # As a new shell finds it.
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
    $found = (Get-Command tj -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
    if ($found -ne $tj) { Fail "$found comes before $tj on PATH; remove it" }
    # An earlier build, as when you roll back, has no programs for chats in apps.
    Quietly { & $tj agents --help } | Out-Null
    if ($LASTEXITCODE -eq 0) {
        & $tj agents
        if ($LASTEXITCODE -ne 0) { Write-Host 'install.ps1: tj works in a terminal, but chats in apps need the step above' }
    } elseif (@('tj-claude.exe', 'tj-codex.exe') | Where-Object { Test-Path (Join-Path (Split-Path $tj) $_) }) {
        Write-Host "install.ps1: this build doesn't run chats in apps; point your app back at claude and codex"
    }
    # Neither answer fails the install, so a caller that reads the last exit code sees none.
    $global:LASTEXITCODE = 0
    Write-Host "install.ps1: installed $built at $tj"
    Write-Host "Open a new terminal in your project and run tj setup."
} finally {
    foreach ($name in $saved.Keys) {
        # A $null would become an empty value instead of no variable.
        if ($null -eq $saved[$name]) { Remove-Item "Env:\$name" -ErrorAction SilentlyContinue }
        else { [Environment]::SetEnvironmentVariable($name, $saved[$name], 'Process') }
    }
}
