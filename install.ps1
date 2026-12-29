# Install tiny on Windows.
#
#   irm https://raw.githubusercontent.com/mattsaund/tiny/main/install.ps1 | iex
#
# Downloads the ready-made tiny.exe from the latest GitHub release, and stops
# if that is not the file that was released. Only when there is none to
# download (no release published, or a branch asked for by name) does it build
# from source, which on Windows needs Rust and the Visual Studio Build Tools;
# it offers to install both. Then it offers what tiny reaches for while it runs
# (git for the git window, ffmpeg for video and audio details) with winget, in
# one question. tiny runs without them.
#
# Override anything with the environment:
#   $env:TINY_REPO         git URL (default: https://github.com/mattsaund/tiny.git)
#   $env:TINY_REF          branch or tag (default: main, which downloads the
#                          newest release); a version tag like v0.4.5 downloads
#                          that release
#   $env:TINY_PREFIX       where tiny.exe lands (default: %USERPROFILE%\.local\bin)
#   $env:TINY_FROM_SOURCE  set to anything to build instead of downloading
#
# Three rules this file keeps, each because breaking it broke an install:
#
#   * It is plain ASCII. Windows PowerShell 5.1 reads a local .ps1 in the ANSI
#     code page, and the last byte of a UTF-8 em dash is, in that code page, a
#     curly double quote, which PowerShell takes as the end of a string.
#
#   * It never sets $ErrorActionPreference to Stop. 5.1 turns every line a
#     native program writes to stderr into an error record once the stream is
#     redirected, and under Stop into a terminating one. git says "Cloning
#     into..." on stderr and cargo says everything there, so Stop ended the
#     script on the first line of perfectly ordinary output. Failures are
#     checked where they happen instead: $LASTEXITCODE after every program, and
#     -ErrorAction Stop on the few cmdlets whose failure matters.
#
#   * It never calls exit. Piped through iex, this runs in the caller's own
#     session, and an exit there closes the window the user typed into, along
#     with the message saying what went wrong.

& {
    $ErrorActionPreference = 'Continue'

    # GitHub only speaks TLS 1.2 and up, and Windows PowerShell 5.1 on an older
    # Windows does not offer it unless asked.
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    function Have([string]$Name) {
        [bool](Get-Command $Name -ErrorAction SilentlyContinue)
    }

    # Whether this is Windows 7 or 8, which tiny has builds of their own for, as
    # Rust makes everything else for Windows 10. They have 6.1 to 6.3 for a
    # version.
    $oldWindows = [Environment]::OSVersion.Version.Major -lt 10

    # --- the readout ----------------------------------------------------------

    # Everything the installer does goes past as a line of its own, scrolling
    # up the window, with one progress bar for the whole install on the line
    # below:
    #
    #   downloading tiny 0.7.4 for Windows (x86_64)
    #     from https://github.com/mattsaund/tiny/releases/download/v0.7.4
    #     tiny-x86_64-pc-windows-msvc.zip, 3.57 MB
    #   installed C:\Users\you\.local\bin\tiny.exe (8.17 MB)
    #     [#########################...]  90%  putting tiny in place
    #
    # A line is written over the bar and the bar drawn again under it, so the
    # bar stays the last line however much goes past above it. The bar goes as
    # spaces first, so a shorter line leaves none of it behind.
    #
    # Not to a console (a CI job, output sent to a file), the lines are written
    # and the bar is not: a bar redrawn with carriage returns into a file is a
    # single unreadable line thousands of characters long.
    $bar = @{ On = $false; At = 0; What = ''; Track = 28; Label = 40; Length = 0 }
    $toConsole = -not [Console]::IsOutputRedirected

    # The bar, over the line it is on: [##########..................]  37%  what
    function Show-Bar {
        $filled = [int][Math]::Floor($bar.At * $bar.Track / 100)
        $track = ('#' * $filled) + ('.' * ($bar.Track - $filled))
        $what = $bar.What
        if ($what.Length -gt $bar.Label) { $what = $what.Substring(0, $bar.Label) }
        Write-Host ("`r  [{0}] {1,3}%  {2}" -f $track, $bar.At, $what.PadRight($bar.Label)) -NoNewline
    }

    # The bar at $Percent of the whole install, beside $What, what is
    # happening. It only goes forward: there is one bar, from the start of the
    # install to its end, and a guess that runs ahead is not taken back.
    #
    # The first one sizes it to the window: a bar wider than the window wraps,
    # and a carriage return cannot reach back up a line to draw it again. A
    # window too narrow for any bar gets the lines alone.
    function Set-Progress([int]$Percent, [string]$What) {
        if ($Percent -gt $bar.At) { $bar.At = [Math]::Min(100, $Percent) }
        $bar.What = $What
        if (-not $toConsole) { return }
        if (-not $bar.On) {
            $columns = 0
            try { $columns = [Console]::WindowWidth } catch { }
            if ($columns -le 0) { $columns = 80 }
            # The brackets, the percentage and the spaces between take 11
            # columns, and the last is left for the cursor.
            $room = $columns - 12
            if ($room -lt 12) { return }
            $bar.Track = if ($room -ge 58) { 28 } else { [int][Math]::Floor($room / 2) }
            $bar.Label = [Math]::Min(40, $room - $bar.Track)
            $bar.Length = 11 + $bar.Track + $bar.Label
            $bar.On = $true
        }
        Show-Bar
    }

    # A line of the readout, above the bar when there is one.
    function Write-Line([string]$Text) {
        if ($bar.On) {
            Write-Host ("`r" + (' ' * $bar.Length) + "`r" + $Text)
            Show-Bar
        }
        else { Write-Host $Text }
    }

    # The bar left as it stands, and what comes next on the line below it.
    function Stop-Bar {
        if ($bar.On) {
            Write-Host ''
            $bar.On = $false
        }
    }

    # The bar wiped away, for a question to have its line, or for another way
    # of installing to start a bar of its own.
    function Clear-Bar {
        if ($bar.On) {
            Write-Host ("`r" + (' ' * $bar.Length) + "`r") -NoNewline
            $bar.On = $false
        }
        $bar.At = 0
    }

    # $Bytes in the README's units, with a point before the decimals even
    # where Windows is set to write a comma, as the README does.
    function Format-Size([long]$Bytes) {
        $c = [Globalization.CultureInfo]::InvariantCulture
        if ($Bytes -ge 1000000) { return [string]::Format($c, '{0:0.00} MB', $Bytes / 1000000) }
        if ($Bytes -ge 1000) { return [string]::Format($c, '{0:0.0} KB', $Bytes / 1000) }
        return "$Bytes bytes"
    }

    # Fetch $Url into the file $Path, the bar going from $From to $To percent
    # as it arrives, and say how many bytes came. Read here a piece at a time:
    # Invoke-WebRequest's own progress bar would be a second bar, and in 5.1 it
    # slows a download down by an order of magnitude besides.
    function Save-Url([string]$Url, [string]$Path, [int]$From, [int]$To, [string]$What) {
        $response = [Net.WebRequest]::Create($Url).GetResponse()
        try {
            $total = $response.ContentLength
            $in = $response.GetResponseStream()
            $out = [IO.File]::Create($Path)
            $got = 0
            try {
                $buffer = New-Object byte[] 65536
                while (($n = $in.Read($buffer, 0, $buffer.Length)) -gt 0) {
                    $out.Write($buffer, 0, $n)
                    $got += $n
                    if ($total -gt 0) {
                        Set-Progress ($From + [int][Math]::Floor($got * ($To - $From) / $total)) $What
                    }
                }
            }
            finally {
                $out.Dispose()
                $in.Dispose()
            }
            return $got
        }
        finally { $response.Close() }
    }

    # Ask a yes-or-no question, where Enter means yes. With nobody there to
    # answer (a CI job, input redirected from somewhere) the answer is no:
    # Read-Host would otherwise wait for an answer that is never coming.
    function Confirm-Yes([string]$Question) {
        Clear-Bar
        if ($env:CI -or [Console]::IsInputRedirected) { return $false }
        $reply = Read-Host "$Question [Y/n]"
        return -not ($reply -match '^[Nn]')
    }

    # --- putting tiny.exe in place --------------------------------------------

    # Copy $From to $Prefix\tiny.exe, over any tiny.exe already there.
    #
    # Windows will not overwrite a program while it runs, but it will rename
    # one: the running copy carries on under its new name, and the next start
    # finds the new one. That is what lets tiny update itself, and lets this
    # run while a tiny is open in another window. The renamed copies are
    # cleared away the next time this runs and they are no longer in use.
    function Install-Exe([string]$From, [string]$Prefix) {
        New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
        $dest = Join-Path $Prefix 'tiny.exe'
        Get-ChildItem -Path $Prefix -Filter 'tiny.exe.old-*' -ErrorAction SilentlyContinue |
            Remove-Item -Force -ErrorAction SilentlyContinue
        if (Test-Path $dest) {
            Remove-Item -Path $dest -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path $dest) {
            $aside = Join-Path $Prefix ('tiny.exe.old-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
            Move-Item -Path $dest -Destination $aside -ErrorAction Stop
        }
        Copy-Item -Path $From -Destination $dest -Force -ErrorAction Stop
        Write-Line "installed $dest ($(Format-Size (Get-Item $dest).Length))"
    }

    # --- the ready-made binary ----------------------------------------------

    # Whether this is Arm64 Windows. Asked of the machine as well as of this
    # process, which may be an x64 PowerShell running under emulation.
    function Test-Arm64 {
        if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') {
            return $true
        }
        $machine = Get-ItemProperty -ErrorAction SilentlyContinue `
            -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
        return [bool]($machine -and $machine.PROCESSOR_ARCHITECTURE -eq 'ARM64')
    }

    # Which version a download from the newest release is. GitHub says, on the
    # way to the file: it sends the request on to the version's own address.
    function Get-ReleaseTag([string]$Url) {
        try {
            $request = [Net.WebRequest]::Create($Url)
            $request.Method = 'HEAD'
            $request.AllowAutoRedirect = $false
            $response = $request.GetResponse()
            try { $where = $response.Headers['Location'] }
            finally { $response.Close() }
            if ($where -match '/releases/download/([^/]+)/') { return $Matches[1] }
        }
        catch { }
        return $null
    }

    # Stop unless the zip at $Path is the file of that name in the release at
    # $From, going by the list every release has of its files and their SHA-256.
    # This is no reason to build instead. The zip came whole and is something
    # else, and whoever is installing it should know.
    function Confirm-Download([string]$Path, [string]$From) {
        $name = Split-Path $Path -Leaf
        $list = "$From/SHA256SUMS"
        $released = $null
        try {
            Save-Url -Url $list -Path "$Path.sums" -From 81 -To 81 -What 'checking the download' | Out-Null
            foreach ($line in [IO.File]::ReadAllLines("$Path.sums")) {
                if ($line -match '^([0-9a-f]{64}) [ *](.+)$' -and $Matches[2] -eq $name) { $released = $Matches[1] }
            }
        }
        catch { }
        if (-not $released) {
            throw "could not check the download, so it was not installed. Its SHA-256 should be in $list, which could not be fetched or does not have it. Run this again in a while"
        }
        # What Get-FileHash does, which the PowerShell of Windows 8 is too old
        # to have.
        $file = [IO.File]::OpenRead($Path)
        try { $bytes = [Security.Cryptography.SHA256]::Create().ComputeHash($file) }
        finally { $file.Dispose() }
        $sum = ([BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
        if ($sum -eq $released) {
            Write-Line "checked it against the release's SHA256SUMS"
            return
        }
        Write-Line "  its SHA-256 is  $sum"
        Write-Line "  and should be   $released"
        throw "the download is not the file that was released, so it was not installed. Run this again, and if it says the same, please report it at $($From -replace '/releases/.*', '/issues')"
    }

    # The release workflow's zip for this machine, unpacked into $Prefix.
    # Returns whether it worked. Every way it can fail (no release yet, no
    # network, a repository that is not on GitHub) is a reason to build
    # instead, not a reason to stop. Only a zip that is not the one that was
    # released is, see Confirm-Download.
    #
    # `main` means the newest release, and a version tag means that one.
    function Install-Prebuilt([string]$Repo, [string]$Ref, [string]$Prefix) {
        $slug = $Repo -replace '^https://github\.com/', '' -replace '\.git$', ''
        if ($slug -match '://' -or $slug -notmatch '^[^/]+/[^/]+$') { return $false }
        $releases = "https://github.com/$slug/releases"

        # Arm64 Windows has a build of its own. A release from before it had
        # one still has the x64 build, which Arm64 Windows runs under
        # emulation, so that is the one to fall back to. A 32-bit Windows runs
        # its own and nothing else.
        $assets = @(@{ Name = 'tiny-x86_64-pc-windows-msvc.zip'; Machine = 'Windows (x86_64)' })
        if (Test-Arm64) {
            $assets = @(@{ Name = 'tiny-aarch64-pc-windows-msvc.zip'; Machine = 'Windows (arm64)' }) + $assets
        }
        elseif (-not [Environment]::Is64BitOperatingSystem) {
            $assets = @(@{ Name = 'tiny-i686-pc-windows-msvc.zip'; Machine = 'Windows (32-bit)' })
        }
        if ($oldWindows) {
            foreach ($asset in $assets) {
                $asset.Name = $asset.Name -replace '-pc-', '-win7-'
                $asset.Machine = $asset.Machine -replace '^Windows', 'Windows 7 and 8'
            }
        }
        $work = Join-Path ([IO.Path]::GetTempPath()) ('tiny-' + [Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force -Path $work | Out-Null
        try {
            Set-Progress 0 'finding the release'
            $zip = $null
            foreach ($asset in $assets) {
                $tag = $Ref
                if ($Ref -eq 'main') { $tag = Get-ReleaseTag "$releases/latest/download/$($asset.Name)" }
                # By its name from here on, and not as the latest, which another
                # can become before the list of its files is fetched.
                if ($tag) {
                    $from = "$releases/download/$tag"
                    Write-Line "downloading tiny $($tag -replace '^v', '') for $($asset.Machine)"
                }
                else {
                    $from = "$releases/latest/download"
                    Write-Line "downloading tiny for $($asset.Machine)"
                }
                Write-Line "  from $from"
                $path = Join-Path $work $asset.Name
                try {
                    $got = Save-Url -Url "$from/$($asset.Name)" -Path $path -From 0 -To 80 -What 'downloading tiny'
                    Write-Line "  $($asset.Name), $(Format-Size $got)"
                    $zip = $path
                    break
                }
                catch { Write-Line '  none published for it' }
            }
            if (-not $zip) {
                Write-Line 'so building from source instead'
                Clear-Bar
                return $false
            }
            Set-Progress 81 'checking the download'
            Confirm-Download -Path $zip -From $from
            Set-Progress 82 'unpacking'
            # What Expand-Archive does, which the PowerShell of Windows 8 is
            # too old to have.
            Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction Stop
            [IO.Compression.ZipFile]::ExtractToDirectory($zip, $work)
            Write-Line "unpacked $(Split-Path $zip -Leaf)"
            $exe = Get-ChildItem -Path $work -Filter 'tiny.exe' -Recurse | Select-Object -First 1
            if (-not $exe) {
                Write-Line 'the download had no tiny.exe in it, so building instead'
                Clear-Bar
                return $false
            }
            # Asked its version before it replaces anything. A tiny.exe that
            # will not start here (a build for another processor, a download
            # cut short) is a reason to build instead.
            Set-Progress 85 'checking that it runs'
            $runs = $null
            try { $runs = & $exe.FullName --version 2>$null } catch { }
            if ($LASTEXITCODE -ne 0 -or -not $runs) {
                Write-Line 'it does not run on this system, so building from source instead'
                Clear-Bar
                return $false
            }
            Write-Line "checked that it runs here: $runs"
            Set-Progress 88 'putting tiny in place'
            Install-Exe -From $exe.FullName -Prefix $Prefix
            return $true
        }
        finally {
            Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
        }
    }

    # --- building from source -----------------------------------------------

    # Whether the MSVC build tools are installed.
    #
    # Not Get-Command cl: the compiler is never on PATH outside a Visual Studio
    # developer prompt, even when it is installed, which is why that check
    # told everyone they had no compiler. vswhere is how Rust itself finds it.
    function Test-Msvc {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (-not (Test-Path $vswhere)) { return $false }
        $found = & $vswhere -latest -products * `
            -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
            -property installationPath 2>$null
        return [bool]$found
    }

    # The Build Tools, offered before Rust rather than after: rustup looks for
    # them as it installs, and finding them already there is what stops it
    # pulling in the whole of Visual Studio on its own account.
    function Confirm-Msvc {
        if (Test-Msvc) { return }
        Write-Host ''
        Write-Host 'Building tiny from source on Windows needs the Visual Studio Build Tools:'
        Write-Host 'the C/C++ compiler and linker Rust uses. They are free, a few gigabytes,'
        Write-Host 'install in the background, and ask for an administrator prompt.'
        if (-not (Confirm-Yes 'Install them now?')) {
            throw 'the Build Tools are needed to build from source: https://visualstudio.microsoft.com/visual-cpp-build-tools/'
        }
        if (-not (Have 'winget')) {
            throw 'winget is not here to install them. Get the Build Tools from https://visualstudio.microsoft.com/visual-cpp-build-tools/ ("Desktop development with C++"), then run this again'
        }
        Write-Host 'installing the Build Tools (this takes a while) ...'
        & winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
            --accept-package-agreements --accept-source-agreements `
            --override '--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        # winget's exit code is not a reliable answer: it is non-zero for
        # "already installed", so ask the same question again instead.
        if (-not (Test-Msvc)) {
            throw 'the Build Tools did not install; see the message above, or install them by hand and run this again'
        }
    }

    function Confirm-Cargo {
        if (Have 'cargo') { return }
        $cargoBin = Join-Path $HOME '.cargo\bin'
        if (Test-Path (Join-Path $cargoBin 'cargo.exe')) {
            $env:PATH = "$cargoBin;$env:PATH"
            return
        }
        Write-Host ''
        Write-Host 'Building tiny needs Rust, and cargo is not installed. It goes in'
        Write-Host '~\.rustup and ~\.cargo, and "rustup self uninstall" removes it again.'
        if (-not (Confirm-Yes 'Install it now?')) { throw 'cargo is needed to build from source: https://rustup.rs' }
        $init = Join-Path ([IO.Path]::GetTempPath()) 'rustup-init.exe'
        Set-Progress 0 'installing Rust'
        Write-Line 'downloading rustup-init.exe'
        Write-Line '  from https://win.rustup.rs/x86_64'
        $got = Save-Url -Url 'https://win.rustup.rs/x86_64' -Path $init -From 0 -To 0 -What 'installing Rust'
        Write-Line "  $(Format-Size $got)"
        # Into the readout, a line a step. Not writing to a console, rustup
        # draws no bars of its own, and the readout's is the only one.
        & $init -y --profile minimal --default-toolchain stable 2>&1 | ForEach-Object { Write-Line "$_" }
        $code = $LASTEXITCODE
        Remove-Item $init -ErrorAction SilentlyContinue
        if ($code -ne 0) { throw 'rustup failed; the output above says why' }
        $env:PATH = "$cargoBin;$env:PATH"
        if (-not (Have 'cargo')) { throw 'cargo is still not on PATH' }
    }

    # Cargo's running commentary, into the readout a line at a time, with the
    # bar under it filling crate by crate. What cargo says about where it was
    # told to install goes unshown: that is a folder of the installer's own,
    # thrown away after, and the line telling you to add it to your PATH is
    # advice nobody should take. The readout says where tiny went instead.
    function Build-Tiny([string]$Source, [string]$Prefix, [string]$Root) {
        New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
        Set-Progress 3 'reading the dependency list'
        Write-Line 'building tiny (this takes a minute the first time)'

        # How many crates the bar counts against. Asking cargo rather than
        # writing a number down keeps the bar right when the dependencies
        # change; if the question fails the bar says what it is compiling
        # instead of how far along it is.
        $total = 0
        $tree = & cargo tree --manifest-path (Join-Path $Source 'Cargo.toml') `
            -e 'normal,build' --prefix none --no-dedupe 2>$null
        if ($LASTEXITCODE -eq 0 -and $tree) {
            $total = @($tree | Where-Object { $_.Trim() } | Sort-Object -Unique).Count
            Write-Line "$total crates to build"
        }

        $done = 0
        # Cargo says what it is doing a line at a time, on stderr. Merged into
        # the pipeline, each line arrives here as it is written.
        & cargo install --path $Source --bin tiny --root $Root 2>&1 | ForEach-Object {
            $line = "$_"
            $trimmed = $line.TrimStart()
            # A path, not a version, after the verb: the end of the build, in
            # the folder tiny comes out of. (Windows may give that folder's
            # name in its short form, so the path is not compared.)
            if ($trimmed -match '^Installing [A-Za-z]:\\' -or $trimmed.StartsWith('Installed package') -or
                $trimmed.StartsWith('warning: be sure to add')) { return }
            Write-Line $line
            if ($trimmed.StartsWith('Compiling ')) {
                $done++
                $name = ($trimmed -split '\s+')[1]
                # tiny's own line comes partway through, when its build
                # script starts. The end is near once every crate but the
                # last few has started: what is left is mostly tiny itself,
                # compiled last and linked whole. The count is only near, as
                # cargo install picks the newest versions it may.
                if ($total -le 0) { Set-Progress 4 "compiling $name" }
                elseif ($done -ge $total - 2) { Set-Progress 93 'compiling tiny' }
                else { Set-Progress (4 + [int][Math]::Floor($done * 89 / $total)) "compiling $name" }
            }
            elseif ($trimmed.StartsWith('Downloaded ') -or $trimmed.StartsWith('Downloading ')) {
                Set-Progress $bar.At 'fetching crates'
            }
            elseif ($trimmed.StartsWith('Updating ')) { Set-Progress $bar.At 'updating the crate index' }
            elseif ($trimmed.StartsWith('Finished ')) { Set-Progress 95 'installing' }
        }
        # All cargo said is on the screen already, the error with it.
        if ($LASTEXITCODE -ne 0) { throw 'the build failed; the output above says why' }
        $exe = Join-Path $Root 'bin\tiny.exe'
        if (-not (Test-Path $exe)) { throw 'the build finished without leaving a tiny.exe' }
        Set-Progress 96 'putting tiny in place'
        Install-Exe -From $exe -Prefix $Prefix
    }

    function Install-FromSource([string]$Repo, [string]$Ref, [string]$Prefix, [bool]$Checkout) {
        if ($oldWindows) {
            throw 'tiny cannot be built on Windows 7 or 8: Rust no longer runs there'
        }
        if (-not [Environment]::Is64BitOperatingSystem) {
            throw 'tiny cannot be built on a 32-bit Windows: the Build Tools it takes need a 64-bit one'
        }
        Confirm-Msvc
        Confirm-Cargo

        $source = $null
        $temp = $false
        # Cargo installs into <root>\bin and keeps its own records in <root>, so
        # it gets a root of its own, thrown away below, and Build-Tiny copies
        # tiny.exe out to $Prefix. Handing it the prefix's parent instead only
        # put the binary in the prefix when the prefix happened to be named bin.
        $root = Join-Path ([IO.Path]::GetTempPath()) ('tiny-root-' + [Guid]::NewGuid().ToString('N'))
        try {
            if ($Checkout) {
                $source = (Get-Location).Path
                Write-Line "building from $source"
            }
            else {
                if (-not (Have 'git')) { throw 'git is needed to fetch the source' }
                $source = Join-Path ([IO.Path]::GetTempPath()) ('tiny-' + [Guid]::NewGuid().ToString('N'))
                $temp = $true
                Set-Progress 1 'fetching the source'
                Write-Line "fetching the source: $Repo ($Ref)"
                # Discarded, not merged: git narrates cloning on stderr, and
                # what matters is only whether it worked.
                & git clone --quiet --depth 1 --branch $Ref $Repo $source 2>$null | Out-Null
                if ($LASTEXITCODE -ne 0) { throw "could not clone $Repo ($Ref)" }
                $commit = & git -C $source log -1 --oneline --no-decorate 2>$null
                if ($commit) { Write-Line "  at $commit" }
            }
            Build-Tiny -Source $source -Prefix $Prefix -Root $root
        }
        finally {
            if ($temp -and $source -and (Test-Path $source)) {
                Remove-Item -Recurse -Force $source -ErrorAction SilentlyContinue
            }
            if (Test-Path $root) { Remove-Item -Recurse -Force $root -ErrorAction SilentlyContinue }
        }
    }

    # --- PATH ---------------------------------------------------------------

    # Put $Prefix on the user's PATH, for good and for this window.
    #
    # The *user* PATH is read and written, not the combined one: writing the
    # combined PATH back would copy every system-wide entry into the user's own.
    function Add-ToPath([string]$Prefix) {
        $user = [Environment]::GetEnvironmentVariable('PATH', 'User')
        if (-not $user) { $user = '' }
        $parts = @($user -split ';' | Where-Object { $_ })
        if ($parts -notcontains $Prefix) {
            [Environment]::SetEnvironmentVariable('PATH', (@($parts + $Prefix) -join ';'), 'User')
            Write-Line "added $Prefix to your PATH, so new terminals will find tiny"
        }
        else { Write-Line "$Prefix is on your PATH already" }
        if (@($env:PATH -split ';') -notcontains $Prefix) {
            $env:PATH = "$env:PATH;$Prefix"
        }
    }

    # --- the Start menu, and opening files from Explorer ---------------------

    # tiny in the Start menu, with its icon (tiny.exe carries it, see
    # build.rs), and among the programs Explorer's "Open with" offers for
    # text. Offered, never made the program for a kind of file: Windows keeps
    # that choice for the person, and asks them. Nothing here is a reason to
    # stop; `tiny --uninstall` takes it all away again.

    # The kinds of file tiny is offered for, by extension: text in the forms
    # people keep it in.
    $TextTypes = @(
        '.txt', '.text', '.md', '.markdown', '.log', '.csv', '.tsv',
        '.json', '.jsonc', '.xml', '.yaml', '.yml', '.toml', '.ini', '.cfg',
        '.conf', '.env', '.rs', '.py', '.js', '.mjs', '.cjs', '.ts', '.tsx',
        '.jsx', '.c', '.h', '.cc', '.cpp', '.hpp', '.cs', '.go', '.java',
        '.kt', '.lua', '.rb', '.php', '.sh', '.bash', '.zsh', '.fish',
        '.ps1', '.psm1', '.bat', '.cmd', '.sql', '.html', '.htm', '.css',
        '.scss', '.diff', '.patch', '.gitignore', '.gitattributes',
        '.editorconfig'
    )

    # Set a value in a key under HKEY_CURRENT_USER, making the key if it is
    # not there. .NET rather than New-Item: New-Item -Force on a key that is
    # already there makes it again, empty, and these keys hold other
    # programs' entries as well as tiny's.
    function Set-UserValue([string]$Key, [string]$Name, [string]$Value) {
        $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Key)
        try { $k.SetValue($Name, $Value) }
        finally { $k.Close() }
    }

    function Install-Menu([string]$Exe) {
        $added = $false
        $what = 'Edit text, notes and code in the terminal'
        # The shortcut. A program Windows runs in a console opens in the
        # terminal Windows is set to use, which is Windows Terminal on 11.
        $programs = [Environment]::GetFolderPath('Programs')
        if ($programs) {
            try {
                $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $programs 'tiny.lnk'))
                $link.TargetPath = $Exe
                $link.WorkingDirectory = $HOME
                $link.IconLocation = "$Exe,0"
                $link.Description = $what
                $link.Save()
                Write-Line "installed $(Join-Path $programs 'tiny.lnk')"
                $added = $true
            }
            catch { }
        }
        # "Open with": the program under its own name, the kind of file it
        # opens, that kind listed under each extension, and the program
        # among those Settings lets you choose a default from.
        try {
            $open = '"' + $Exe + '" "%1"'
            $icon = '"' + $Exe + '",0'
            $app = 'Software\Classes\Applications\tiny.exe'
            Set-UserValue $app 'FriendlyAppName' 'tiny'
            Set-UserValue "$app\DefaultIcon" '' $icon
            Set-UserValue "$app\shell\open\command" '' $open
            $kind = 'Software\Classes\tiny.text'
            Set-UserValue $kind '' 'Text'
            Set-UserValue "$kind\DefaultIcon" '' $icon
            Set-UserValue "$kind\shell\open\command" '' $open
            $caps = 'Software\tiny\Capabilities'
            Set-UserValue $caps 'ApplicationName' 'tiny'
            Set-UserValue $caps 'ApplicationDescription' $what
            Set-UserValue $caps 'ApplicationIcon' $icon
            foreach ($ext in $TextTypes) {
                Set-UserValue "$app\SupportedTypes" $ext ''
                Set-UserValue "Software\Classes\$ext\OpenWithProgids" 'tiny.text' ''
                Set-UserValue "$caps\FileAssociations" $ext 'tiny.text'
            }
            Set-UserValue 'Software\RegisteredApplications' 'tiny' $caps
            # Tell Explorer, which otherwise finds out when it next looks.
            if (-not ('Tiny.Shell' -as [type])) {
                Add-Type -Namespace Tiny -Name Shell -ErrorAction Stop -MemberDefinition `
                    '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint f, IntPtr a, IntPtr b);'
            }
            [Tiny.Shell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
            # Every kind of file it is offered for, a row at a time.
            Write-Line "offered by Explorer's Open with for $($TextTypes.Count) kinds of file:"
            $row = ' '
            foreach ($ext in $TextTypes) {
                if ($row.Length + $ext.Length + 1 -gt 72) {
                    Write-Line $row
                    $row = ' '
                }
                $row += " $ext"
            }
            Write-Line $row
            $added = $true
        }
        catch { }
        return $added
    }

    # --- what tiny reaches for while it runs --------------------------------

    # tiny runs on its own. Two programs make parts of it work, and those that
    # are missing are offered together, in one question:
    #
    #   git      the git window
    #   ffprobe  the size and length of a video or a song (part of ffmpeg)
    #
    # A no, or no winget, leaves tiny working without them. Not asked again
    # when tiny is updating itself: that was answered when it was installed.
    function Install-Extras {
        if ($env:TINY_UPDATE) { return }
        $missing = @()
        if (-not (Have 'git')) {
            $missing += @{ Id = 'Git.Git'; Why = 'git      the git window' }
        }
        if (-not (Have 'ffprobe')) {
            $missing += @{ Id = 'Gyan.FFmpeg'; Why = 'ffmpeg   the size and length of videos and songs' }
        }
        if ($missing.Count -eq 0) { return }
        Write-Host ''
        Write-Host 'tiny can also use these, which are not installed:'
        foreach ($m in $missing) { Write-Host "  $($m.Why)" }
        if (-not (Have 'winget')) {
            Write-Host 'install them to turn those on; tiny works without them'
            return
        }
        if (-not (Confirm-Yes 'Install them with winget?')) {
            Write-Host 'skipped; tiny works without them'
            return
        }
        foreach ($m in $missing) {
            & winget install --id $m.Id --exact --accept-package-agreements --accept-source-agreements
        }
        Write-Host 'open a new terminal for tiny to find them'
    }

    # --- the whole of it ----------------------------------------------------

    function Install-Tiny {
        $repo = if ($env:TINY_REPO) { $env:TINY_REPO } else { 'https://github.com/mattsaund/tiny.git' }
        $ref = if ($env:TINY_REF) { $env:TINY_REF } else { 'main' }
        $prefix = if ($env:TINY_PREFIX) { $env:TINY_PREFIX } else { Join-Path $HOME '.local\bin' }
        $binary = Join-Path $prefix 'tiny.exe'

        # Running from inside a checkout means "build this", so a checkout
        # never downloads. Nor does naming a branch: a branch today is not what
        # any release was. A version tag names its release exactly.
        $checkout = (Test-Path 'Cargo.toml') -and
            (Select-String -Path 'Cargo.toml' -Pattern 'name = "tiny"' -Quiet)
        $released = ($ref -eq 'main') -or ($ref -match '^v[0-9]')
        $installed = $false
        if (-not $checkout -and -not $env:TINY_FROM_SOURCE -and $released) {
            $installed = Install-Prebuilt -Repo $repo -Ref $ref -Prefix $prefix
        }
        if (-not $installed) {
            Install-FromSource -Repo $repo -Ref $ref -Prefix $prefix -Checkout $checkout
        }
        if (-not (Test-Path $binary)) { throw "expected a binary at $binary" }

        Set-Progress 92 'adding it to your PATH'
        Add-ToPath -Prefix $prefix
        Set-Progress 95 'the Start menu'
        $menu = Install-Menu -Exe $binary
        Set-Progress 100 'done'
        Stop-Bar
        Install-Extras
        Write-Host ''
        Write-Host "installed $binary"
        # tiny updating itself already knows where it is and how to start; it
        # says so itself, straight after this.
        if ($env:TINY_UPDATE) { return }
        if ($menu) {
            Write-Host 'tiny is in the Start menu. To open text files with it, right-click one,'
            Write-Host 'then Open with, Choose another app, tiny, Always.'
        }
        Write-Host 'run it with:      tiny ~\notes'
        Write-Host 'remove it with:   tiny --uninstall'
    }

    try {
        Install-Tiny
        # And a clean code when it worked. The download path runs no program
        # of its own, so without this anything checking $LASTEXITCODE reads
        # whatever was there before (often $null, which PowerShell holds to
        # be "not 0").
        $global:LASTEXITCODE = 0
    }
    catch {
        Stop-Bar
        Write-Host "install: $($_.Exception.Message)" -ForegroundColor Red
        # Not exit, which would close the window. A failed exit code is still
        # there for anything that checks: a CI job, a script.
        $global:LASTEXITCODE = 1
    }
}
