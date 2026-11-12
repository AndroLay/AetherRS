# Uji toast Windows (Fase 7 Task 1 Step 4). Hanya ditulis; dijalankan oleh pengguna di mode shell.
# Mengirim satu toast uji memakai AUMID PowerShell bawaan. Hasil (tampil / tidak tampil) dicatat di rencana-shell-penuh.md.
$ErrorActionPreference = 'Stop'

try {
    [void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
    [void][Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime]

    $aumid = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
    $template = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent(
        [Windows.UI.Notifications.ToastTemplateType]::ToastText02)
    $texts = $template.GetElementsByTagName('text')
    [void]$texts.Item(0).AppendChild($template.CreateTextNode('Win12 - toast uji'))
    [void]$texts.Item(1).AppendChild($template.CreateTextNode('Jika Anda melihat ini, toast berfungsi di mode shell.'))

    $toast = [Windows.UI.Notifications.ToastNotification]::new($template)
    $notifier = [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($aumid)
    $notifier.Show($toast)
    Write-Output 'Toast uji dikirim. Catat hasilnya: tampil atau tidak tampil.'
}
catch {
    Write-Output ('Gagal mengirim toast uji: ' + $_.Exception.Message)
    Write-Output 'Batasan: jalur identitas paket sparse + sertifikat (butuh admin) hanya opsi masa depan.'
    exit 1
}
