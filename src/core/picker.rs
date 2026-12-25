//! Windows dosya/klasör seçicileri (PowerShell + WinForms köprüsü, ek kurulum gerektirmez).

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

fn run_ps(script: &str) -> Option<String> {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-STA", "-Command", script]);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn pick_folder() -> Option<String> {
    let script = r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = 'Vela için dizi veya film klasörünü seçin'; $d.ShowNewFolderButton = $false; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath }"#;
    run_ps(script)
}

pub fn pick_video_files() -> Vec<String> {
    let script = r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Vela için video dosyalarını seçin'; $d.Multiselect = $true; $d.Filter = 'Video dosyaları|*.mp4;*.mkv;*.webm;*.mov;*.m4v;*.avi;*.ts;*.m2ts;*.wmv;*.flv;*.mpg;*.mpeg|Tüm dosyalar|*.*'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { $d.FileNames | ForEach-Object { Write-Output $_ } }"#;
    run_ps(script)
        .map(|text| text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn pick_subtitle_file() -> Option<String> {
    let script = r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Altyazı dosyası seçin'; $d.Multiselect = $false; $d.Filter = 'Altyazı dosyaları|*.srt;*.vtt;*.ass;*.ssa|Tüm dosyalar|*.*'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"#;
    run_ps(script)
}
