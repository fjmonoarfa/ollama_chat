use std::net::SocketAddr;

use tokio::net::TcpListener;
use tracing::info;
use tracing_subscriber::EnvFilter;

use ollama_chat_rust::{
    app::{build_router, AppState},
    config::AppConfig,
};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let config = AppConfig::load().unwrap_or_else(|err| {
        eprintln!("Konfigurasi tidak valid: {err}");
        std::process::exit(1);
    });

    let bind_addr = format!("{}:{}", config.server_host, config.server_port);
    let ollama_url = config.ollama_base_url.clone();
    let default_model = config.default_model.clone();

    let state = AppState::build(config, None).unwrap_or_else(|err| {
        eprintln!("Gagal memulai aplikasi: {err}");
        std::process::exit(1);
    });

    let listener = TcpListener::bind(&bind_addr).await.unwrap_or_else(|err| {
        eprintln!("Gagal bind ke {bind_addr}: {err}");
        std::process::exit(1);
    });

    info!(
        "Ollama Chat (Rust/Axum) berjalan di http://{bind_addr} (Ollama: {ollama_url}, model default: {default_model})"
    );

    let router = build_router(state).into_make_service_with_connect_info::<SocketAddr>();
    if let Err(err) = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("Server error: {err}");
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut sig) = signal(SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("Menerima sinyal berhenti, menutup server dengan aman...");
}
