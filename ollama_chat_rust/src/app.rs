use std::sync::Arc;

use axum::{
    extract::DefaultBodyLimit,
    http::{StatusCode, Uri},
    middleware,
    response::IntoResponse,
    routing::{get, patch, post},
    Json, Router,
};
use serde_json::json;
use tower_http::services::ServeDir;

use crate::{
    config::AppConfig,
    db::{
        conn_repo::DbConnectionRepo,
        notebook_repo::NotebookRepo,
        repo::{ConversationRepo, MessageRepo, SettingsRepo},
        user_repo::UserRepo,
        Database,
    },
    routes::{
        attachments_api, auth_api, chat_api, conversations_api, db_connections_api, models_api,
        notebook_api, pages, settings_api,
    },
    security::{
        csrf::csrf_middleware,
        headers::security_headers_middleware,
        rate_limit::SlidingWindowLimiter,
    },
    services::{
        chat_service::ChatService,
        ollama_client::{HttpOllamaClient, OllamaBackend},
        stream_registry::ActiveStreamRegistry,
    },
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub user_repo: UserRepo,
    pub conv_repo: ConversationRepo,
    pub msg_repo: MessageRepo,
    pub settings_repo: SettingsRepo,
    pub notebook_repo: NotebookRepo,
    pub conn_repo: DbConnectionRepo,
    pub ollama: Arc<dyn OllamaBackend>,
    pub chat_service: ChatService,
    pub rate_limiter: SlidingWindowLimiter,
}

impl AppState {
    pub fn build(config: AppConfig, ollama_override: Option<Arc<dyn OllamaBackend>>) -> Result<Self, String> {
        let db = Database::new(config.database_path.clone());
        db.initialize()
            .map_err(|e| format!("Gagal menginisialisasi database SQLite: {e}"))?;

        let user_repo = UserRepo::new(db.clone());
        user_repo
            .ensure_initial_admin(
                &config.initial_admin_user,
                config.initial_admin_password.as_deref(),
            )
            .map_err(|e| format!("Gagal membuat user awal: {e:?}"))?;

        let ollama: Arc<dyn OllamaBackend> = match ollama_override {
            Some(stub) => stub,
            None => Arc::new(HttpOllamaClient::new(
                config.ollama_base_url.clone(),
                config.ollama_connect_timeout_secs,
                config.ollama_read_timeout_secs,
            )?),
        };

        let conv_repo = ConversationRepo::new(db.clone());
        let msg_repo = MessageRepo::new(db.clone());
        let settings_repo = SettingsRepo::new(db.clone(), &config.default_model);
        let notebook_repo = NotebookRepo::new(db.clone());
        let conn_repo = DbConnectionRepo::new(db, config.session_secret.clone());
        let registry = ActiveStreamRegistry::new();
        let chat_service = ChatService::new(
            conv_repo.clone(),
            msg_repo.clone(),
            settings_repo.clone(),
            notebook_repo.clone(),
            conn_repo.clone(),
            Arc::clone(&ollama),
            registry,
        );

        Ok(Self {
            config: Arc::new(config),
            user_repo,
            conv_repo,
            msg_repo,
            settings_repo,
            notebook_repo,
            conn_repo,
            ollama,
            chat_service,
            rate_limiter: SlidingWindowLimiter::new(),
        })
    }
}

async fn api_fallback(uri: Uri) -> impl IntoResponse {
    if uri.path().starts_with("/api/") {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "success": false, "error": "Endpoint tidak ditemukan.", "code": "NOT_FOUND" })),
        )
            .into_response()
    } else {
        (StatusCode::NOT_FOUND, "Not Found").into_response()
    }
}

pub fn build_router(state: AppState) -> Router {
    let static_service = ServeDir::new(&state.config.static_dir);

    Router::new()
        .route("/", get(pages::index))
        // Auth & User Management
        .route("/api/auth/me", get(auth_api::get_me))
        .route("/api/auth/login", post(auth_api::login_local))
        .route("/api/auth/logout", post(auth_api::logout))
        .route("/api/auth/password", post(auth_api::change_own_password))
        .route("/api/auth/oidc/login", get(auth_api::oidc_login))
        .route("/api/auth/oidc/callback", get(auth_api::oidc_callback))
        .route(
            "/api/admin/users",
            get(auth_api::admin_list_users).post(auth_api::admin_create_user),
        )
        .route(
            "/api/admin/users/:user_id",
            patch(auth_api::admin_update_user).delete(auth_api::admin_delete_user),
        )
        // Models & Health
        .route("/api/health", get(models_api::get_health))
        .route("/api/models", get(models_api::list_models))
        // Conversations & Chat
        .route(
            "/api/conversations",
            get(conversations_api::list_conversations)
                .post(conversations_api::create_conversation)
                .delete(conversations_api::clear_all_conversations),
        )
        .route(
            "/api/conversations/:conversation_id",
            get(conversations_api::get_conversation)
                .patch(conversations_api::update_conversation)
                .delete(conversations_api::delete_conversation),
        )
        .route(
            "/api/conversations/:conversation_id/export",
            get(conversations_api::export_conversation),
        )
        .route("/api/chat/stream", post(chat_api::stream_chat))
        .route("/api/chat/stop", post(chat_api::stop_chat_stream))
        .route("/api/messages/:message_id/edit", post(chat_api::edit_message))
        .route(
            "/api/conversations/:conversation_id/regenerate",
            post(chat_api::regenerate_message),
        )
        // NotebookLM Sources
        .route(
            "/api/notebook/sources",
            get(notebook_api::list_sources).post(notebook_api::upload_source),
        )
        .route(
            "/api/notebook/sources/:source_id",
            get(notebook_api::get_source_detail)
                .patch(notebook_api::toggle_source)
                .delete(notebook_api::delete_source),
        )
        // External Database Connectors (MySQL / PostgreSQL)
        .route(
            "/api/db-connections",
            get(db_connections_api::list_connections).post(db_connections_api::create_connection),
        )
        .route(
            "/api/db-connections/:conn_id",
            patch(db_connections_api::update_connection)
                .delete(db_connections_api::delete_connection),
        )
        .route(
            "/api/db-connections/:conn_id/test",
            post(db_connections_api::test_connection),
        )
        // Settings & Attachments
        .route(
            "/api/settings",
            get(settings_api::get_settings)
                .patch(settings_api::update_settings)
                .put(settings_api::update_settings),
        )
        .route("/api/settings/reset", post(settings_api::reset_settings))
        .route("/api/attachments/:attachment_id", get(attachments_api::get_attachment))
        .nest_service("/static", static_service)
        .fallback(api_fallback)
        .layer(DefaultBodyLimit::max(26 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), csrf_middleware))
        .layer(middleware::from_fn(security_headers_middleware))
        .with_state(state)
}
