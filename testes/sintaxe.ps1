# Confere a sintaxe de scripts PowerShell sem executa-los.
# Uso: powershell -File testes\sintaxe.ps1 <arquivo.ps1> [outros...]
$failed = 0
foreach ($path in $args) {
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile((Resolve-Path $path), [ref]$null, [ref]$errors)
    "$(Split-Path -Leaf $path): erros de sintaxe: $($errors.Count)"
    $errors | Select-Object -First 5 | ForEach-Object { "    linha $($_.Extent.StartLineNumber): $($_.Message)" }
    if ($errors.Count -gt 0) { $failed++ }
}
exit $failed
