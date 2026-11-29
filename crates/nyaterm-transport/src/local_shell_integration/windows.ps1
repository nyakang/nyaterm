# Run after profiles, without changing them or replacing their prompt output.
if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage' -and
    -not (Get-Variable -Name __NyaTermDirectoryPrompt -Scope Global -ErrorAction Ignore)) {
    $global:__NyaTermDirectoryPrompt = $function:prompt
    function global:prompt {
        $nyaFailed = -not $global:?
        # Restore failure immediately before calling the saved prompt. Ignore
        # avoids adding a synthetic error to the user's $Error collection.
        # These built-ins do not change LASTEXITCODE; leave it entirely to the
        # original prompt, including when it is unset under StrictMode.
        if ($nyaFailed) { Write-Error 'NyaTerm prompt status' -ErrorAction Ignore }
        $nyaPrompt = $global:__NyaTermDirectoryPrompt.Invoke()
        $nyaReport = ''
        if ($PWD.Provider.Name -eq 'FileSystem') {
            $nyaReport = "$([char]27)]9;9;$($PWD.ProviderPath)$([char]7)"
        }
        # Let the PowerShell host render Unicode; Console.Write can encode through
        # the legacy console code page on Windows PowerShell 5.1.
        "$nyaReport$nyaPrompt"
    }
}
