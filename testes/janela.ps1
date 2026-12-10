# Dirige a janela do programa de verdade, sem ninguem clicar: espera o status,
# clica em Hostear, espera o servidor abrir, manda um comando, clica em Parar e
# salvar e confere que voltou ao estado inicial. Guarda prints de cada etapa.
#
# Uso: powershell -File testes\janela.ps1 -Gui <pasta do grupo>\scripts\gui.ps1 -OutDir <pasta dos prints>
# (para usar o nucleo em Rust, defina antes MC_NUCLEO com o caminho do mcc.exe)
param([string]$Gui, [string]$OutDir)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
. $Gui -NoShow

function Save-Shot($name) {
    $Window.UpdateLayout()
    $content = $Window.Content
    $bitmap = New-Object Windows.Media.Imaging.RenderTargetBitmap ([int]$content.ActualWidth), ([int]$content.ActualHeight), 96, 96, ([Windows.Media.PixelFormats]::Pbgra32)
    $visual = New-Object Windows.Media.DrawingVisual
    $context = $visual.RenderOpen()
    $context.DrawRectangle($Window.Background, $null, (New-Object Windows.Rect 0, 0, $content.ActualWidth, $content.ActualHeight))
    $context.DrawRectangle((New-Object Windows.Media.VisualBrush $content), $null, (New-Object Windows.Rect 0, 0, $content.ActualWidth, $content.ActualHeight))
    $context.Close()
    $bitmap.Render($visual)
    $encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $stream = [IO.File]::Create((Join-Path $OutDir "$name.png")); $encoder.Save($stream); $stream.Close()
    [Console]::WriteLine("ETAPA $name | titulo=[$($StatusTitle.Text)] botao=[$($PrimaryBtn.Content)] endereco=[$($AddressText.Text)]")
}
function Click($button) { $button.RaiseEvent((New-Object Windows.RoutedEventArgs ([Windows.Controls.Primitives.ButtonBase]::ClickEvent))) }

[Console]::WriteLine("nucleo usado: $(if ($CoreExe) { $CoreExe } else { 'host.ps1' })")
$script:Step = 0; $script:Waited = 0; $script:Hold = 0
$driver = New-Object Windows.Threading.DispatcherTimer
$driver.Interval = [TimeSpan]::FromMilliseconds(500)
$driver.Add_Tick({
    try {
        $script:Waited++
        if ($script:Waited -gt 500) { [Console]::WriteLine("TEMPO ESGOTADO na etapa $($script:Step)"); if ($script:Proc) { Send-ToHost 'stop' }; $driver.Stop(); $Window.Close(); return }
        $idle = ($null -eq $script:Proc)
        switch ($script:Step) {
            0 { if ($idle -and $script:Status) { Save-Shot '1-parado'; Click $PrimaryBtn; $script:Step = 1 } }
            1 { if ($script:Phase -eq 'running' -and -not $script:Shot2) { $script:Shot2 = $true; Save-Shot '2-carregando' }
                if ($script:Phase -eq 'ready') { $CommandBox.Text = '/list'; Send-Command; $script:Step = 2; $script:Hold = 0 } }
            2 { $script:Hold++; if ($script:Hold -ge 6) { Save-Shot '3-hosteando'; Click $PrimaryBtn; $script:Step = 3 } }
            3 { if ($idle -and $script:Status -and $null -eq $script:Kind) { $script:Hold++; if ($script:Hold -ge 10) { Save-Shot '4-depois'; $driver.Stop(); $Window.Close() } } }
        }
    } catch { [Console]::WriteLine("ERRO NO TESTE: $_ $($_.ScriptStackTrace)"); $driver.Stop(); $Window.Close() }
})
$driver.Start()
$Window.ShowDialog() | Out-Null
[Console]::WriteLine('--- quadro de mensagens ---')
[Console]::WriteLine($LogBox.Text)
