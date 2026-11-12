# Pengukuran Fase 4

Diisi oleh `tools\measure-win12.ps1 -Append` (satu baris per pengukuran, ditambahkan di bawah tabel). Bagian
Referensi hanya menyalin angka dari `04-optimize.md`; bukan hasil ukur baru.

## Referensi (dari rencana)

- 2026-11-11, build B324F217, mode biasa 40–60 s setelah mulai: privat 26,6–28,7 MB, 757 handle, 29 thread,
  121 modul, CPU diam 0,01%.
- 2026-11-11, mode shell: win12shell 25,1 MB / 584 handle; total proses shell 111 MB (SearchHost 58,3 MB,
  ShellHost 26,3 MB). Angka 111 MB belum menghitung WebView2.
- 2026-11-12, mode biasa: SearchHost 56,5 MB + 6 proses msedgewebview2 = 184,5 MB; StartMenuExperienceHost
  91,3 MB; ShellExperienceHost 34,6 MB; ShellHost 26,6 MB.
- Riwayat handle: 2026-11-05 571–675; 2026-11-11 19.15: 1.083 handle / 56,2 MB (build lama).

## Hasil

| Tanggal | Build | Mode | Privat MB | WS MB | Handle | Thread | Modul | GDI | USER | Catatan |
|---|---|---|---|---|---|---|---|---|---|---|
| 2026-11-12 11:10 | exe 2026-11-11 19:42 | biasa | 46.9 | 24.3 | 965 | 19 | 135 | 84 | 65 | baseline; SearchHost+WebView2 272.4 MB; host 960.3 MB |
