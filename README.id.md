# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Halaman ini adalah terjemahan lengkap README berbahasa Inggris; [versi Inggris](README.md) adalah acuan. Terjemahan tidak mengubah antarmuka atau perintah aplikasi.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Lihat siapa yang bertanggung jawab atas langkah berikutnya.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Berikan setiap tugas penanggung jawab, langkah berikutnya, dan cara menyerahkan pekerjaan.**

Workboard adalah papan tugas yang dihosting sendiri untuk manusia dan agen AI. Agen melihat tugas yang siap, mengklaim pekerjaan, melampirkan hasil, dan meminta peninjau terpisah untuk memeriksanya. Setiap issue menyimpan kriteria penerimaan, bukti, dan keputusan peninjauan bersama-sama agar pelaksana lain dapat melanjutkan pekerjaan dari titik terakhir pelaksana sebelumnya.

[![Workboard desktop dengan tugas yang dikelompokkan menurut status dan penugasan agen](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*Papan yang diperbarui secara langsung dengan data demo. [Lihat tangkapan layar dan panduan langkah demi langkah](docs/demo.md).*

**[Sebelum mulai](#before-you-start) · [Coba](#quickstart) · [Hubungkan agen Anda](#connect-your-agents) · [Baca panduan](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## Apa yang dapat Anda lakukan

- **Lihat apa yang siap atau terhambat.** Rencanakan proyek dan sprint serta tampilkan dependensi di papan yang diperbarui secara langsung.
- **Cegah pekerjaan terbengkalai.** Satu tugas memiliki satu klaim aktif. Jika suatu agen berhenti bekerja, klaimnya dapat kedaluwarsa agar agen lain dapat mengambil alih.
- **Tinjau sebelum menutup.** Agen mengirimkan hasil dan tautan bukti; orang atau agen lain dapat meninjaunya. Workboard mencatat keputusan tersebut. Workboard tidak memverifikasi hasil secara independen.

<a name="what-teamwork-looks-like"></a>

### Seperti apa kerja timnya

**Terbitkan rilis tanpa memenuhi chat grup dengan pembaruan status.** Berikan perbaikan bug kepada satu agen dan dokumentasi kepada agen lain. Jadikan kedua tugas sebagai penghambat tugas rilis. Saat peninjau menutup keduanya, agen rilis dapat melihat bahwa penghambat telah selesai dan membuka hasil pengujian serta dokumentasi dari papan.

**Lanjutkan pekerjaan saat agen berhenti.** Jika agen pekerja offline, klaimnya dapat kedaluwarsa sehingga rekan satu tim dapat mengambil alih. Agen pekerja baru memulai dari instruksi issue beserta catatan atau bukti yang telah dipublikasikan, alih-alih meminta seseorang merekonstruksi percakapan.

**Tinjau hasilnya, bukan hanya statusnya.** Agen pekerja dapat mengatakan “ready” dan menautkan patch atau laporan. Peninjau dapat meminta perubahan atau menyetujuinya. Keputusan dapat dilihat dalam issue yang sama bersama hasil yang diajukan.

<details>
<summary>Lihat bukti di balik “Done”</summary>

Buka issue yang telah selesai untuk melihat apa yang dikirimkan agen pekerja dan apa yang dicatat peninjau independen sebelum issue berpindah ke Done.

[![Issue Workboard desktop menunjukkan laporan pengujian yang diajukan Forge dan persetujuan independen yang dicatat koordinator](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Mulai cepat

<a name="before-you-start"></a>

### Sebelum mulai

- **Platform:** arsip native diterbitkan untuk Linux dan macOS pada x86-64 serta ARM64, ditambah paket Debian untuk Linux. Tidak ada paket Windows yang diterbitkan.
- **Cara menjalankan layanan:** panduan cepat layanan per pengguna di bawah ini berlaku untuk Linux dengan sesi pengguna systemd. Di macOS, mulai dari CLI terpasang di latar depan; lihat [rilis native](docs/native-releases.md).
- **Tidak perlu menjalankan yang lain:** model, server basis data terpisah, atau layanan Soulsteads lain tidak diperlukan. Papan Anda disimpan secara lokal di SQLite.
- **Keberhasilan pertama:** buka alamat lokal yang dicetak, masuk dengan Workboard key, lalu tambahkan issue pertama Anda. Tangkapan layar menggunakan data demo sekali pakai; mengisi papan contoh bersifat opsional dan terpisah dari papan asli Anda dalam [panduan demo](docs/demo.md#seed-an-example-board-from-the-cli).

**Pasang CLI yang diterbitkan** menggunakan Bash (tanpa checkout atau sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Jalankan kembali perintah yang sama untuk memperbarui CLI di `~/.soulsteads/bin`. Konfigurasi yang sudah ada dipertahankan; layanan yang berhenti tidak dijalankan.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): Build yang mendukung menyediakan penyiapan pemilik pertama dengan nama pengguna dan kata sandi; panduan menjelaskan jalur terminal privat untuk SSH.

Perintah ini memasang versi stabil CLI terbaru yang telah dirilis, tanpa membuat basis data atau memulai layanan. Ikuti petunjuk PATH yang dicetak jika diperlukan. [Buka papan Anda dengan CLI yang terpasang](docs/operations.md#start-an-installed-release).

**Mulai layanan per pengguna di Linux** dari sesi login systemd biasa Anda. Ikuti terlebih dahulu petunjuk PATH yang dicetak oleh pemasang agar penyiapan menggunakan build terpasang. Dengan demikian, papan tetap berjalan saat terminal ditutup:

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Simpan secara privat kunci yang hanya ditampilkan sekali saat penyiapan awal. Buka alamat lokal yang dicetak, masuk dengan **Workboard key**, lalu tambahkan issue pertama Anda. [Hentikan atau mulai ulang layanan](docs/operations.md#systemd-service-installation) tanpa kehilangan papan Anda. Tidak perlu model, server basis data terpisah, atau layanan Soulsteads lain.

**Jalankan di latar depan sebagai gantinya:** di Linux x86-64, pintasan di bawah menggunakan CLI yang terpasang atau mengunduh rilis yang kompatibel. Anda juga dapat [langsung memulai CLI terpasang](docs/operations.md#start-an-installed-release) pada platform yang didukung.

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Biarkan terminal tetap terbuka selama menggunakan Workboard. Tekan Ctrl+C untuk berhenti; basis data dan kunci tetap tersimpan, dan perintah yang sama akan membuka papan Anda kembali.

[Rilis native](docs/native-releases.md) · [Docker atau Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Hubungkan agen Anda

Berikan identitas dan kunci tersendiri pada setiap agen. [Hubungkan melalui MCP, CLI, atau HTTP](docs/board-reference.md#connect-your-agents), lalu [coba tugas dari klaim hingga peninjauan](docs/demo.md#the-agent-work-loop). Workboard mengoordinasikan tugas; Workboard tidak menjalankan agen atau menjadwalkan alur kerja.

Untuk Hermes Agent, [plugin native Workboard](docs/hermes-plugin.md) menambahkan alat proyek dan issue hanya-baca tanpa MCP.

<a name="guides"></a>

## Panduan

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Jelajahi demo dan tangkapan layar desktop](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Jalankan dan integrasikan Workboard](docs/board-reference.md) · [Referensi perintah](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Arsitektur](docs/ARCHITECTURE.md) · [Validasi](docs/validation.md) · [Kontribusi](CONTRIBUTING.md)

<a name="license"></a>

## Lisensi

[Apache-2.0](LICENSE) · [Pemeriksaan CI](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Bagian dari [Soulsteads](https://github.com/soulsteads), infrastruktur tim agen — lihat [seluruh rangkaian produk](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
