# Ollama Chat — Gemini-Style Web UI (Python Flask & Rust Axum)

Aplikasi web chat bergaya **Google Gemini** yang terhubung ke server **Ollama** (`http://10.75.1.49:11434`), tersedia dalam dua implementasi lengkap:

1. **Versi Python / Flask** (root direktori `app/`, `run.py`, `tests/`)
2. **Versi Rust / Axum (Full Refactor & Produksi)** (`ollama_chat_rust/`) — terkompilasi & terpasang sebagai layanan `systemd` pada `10.75.1.49:54321`.

## Fitur Utama

- **Antarmuka Gemini Bahasa Indonesia**: Tema Gelap & Terang (*Material 3 tokens*), sidebar riwayat obrolan (sematkan, cari, ganti nama, ekspor `.md`/`.json`, hapus), percabangan Edit & Buat Ulang, Obrolan Sementara, serta blok **Proses Berpikir** (*collapsible accordion* dengan timer langsung) untuk model reasoning seperti `hf.co/webAI-Official/TwIL-LM3-Pro:Q4_K_M` dan `hf.co/webAI-Official/TwIL-8B:Q4_K_M-balanced`.
- **Autentikasi & Manajemen Pengguna (Rust)**: Login akun lokal berbasis **Argon2** + sesi bertanda tangan **HMAC-SHA256**, isolasi riwayat per pengguna, panel kelola user admin, serta dukungan **OIDC Authorization Code + PKCE** untuk integrasi SSO BPS (`accounts.bps.go.id/realms/pegawai`).
- **NotebookLM Sumber Rujukan (Rust)**: Unggah dokumen **PDF, DOCX, Markdown, CSV/TSV, JSON, SQL, dan Teks**, ekstraksi otomatis, pemotongan chunk, dan pencarian **SQLite FTS5 (BM25)** sebagai rujukan utama percakapan dengan sitasi `[Sumber X]`.
- **Tools AI (Rust)**:
  - **Konektor Database MySQL & PostgreSQL**: Pengaturan per koneksi antara **Opsi A (`read_only`)** dan **Opsi B (`read_write`)**, dengan validasi query dan enkripsi password tersimpan.
  - **Akses Internet**: `web_search` dan `web_fetch` (dibatasi ke IP publik internet).
  - **Akses Jaringan Lokal (LAN)**: `lan_dns_lookup`, `lan_tcp_check`, dan `lan_http_get` (dengan pemblokiran IP metadata cloud).
- **Keamanan**: CSRF synchronizer token + `Sec-Fetch-Site` + `Origin`, Content-Security-Policy ketat (tanpa inline script maupun CDN eksternal; `marked`, `DOMPurify`, dan `highlight.js` di-vendor lokal), proteksi SSRF, serta rate limiting + pembatasan stream konkuren.

## Menjalankan Versi Rust (`ollama_chat_rust/`)

```bash
cd ollama_chat_rust
cp .env.example .env
# Sesuaikan SESSION_SECRET, INITIAL_ADMIN_PASSWORD, dan OLLAMA_BASE_URL di .env
cargo test
cargo build --release
./target/release/ollama_chat_rust
```

## Menjalankan Versi Python / Flask

```bash
python -m venv .venv
# Aktifkan venv lalu instal dependensi:
pip install -r requirements.txt
cp .env.example .env
python run.py
```

## Riwayat Percakapan

Ringkasan lengkap percakapan pengembangan proyek ini tersimpan pada [docs/CONVERSATION.md](docs/CONVERSATION.md).
