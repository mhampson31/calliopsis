use axum::{Router, response::Html, routing::get};
use serde::Deserialize;
use std::fs;
use time::Duration;
use tokio::{signal, task::AbortHandle};
use tower_sessions::{ExpiredDeletion, Expiry, Session, SessionManagerLayer};
use tower_sessions_sqlx_store::{PostgresStore, sqlx::PgPool};
use tracing::{Level, event, instrument};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Deserialize)]
struct Config {
    database: Database,
}

#[derive(Deserialize)]
#[serde(default)]
struct Database {
    url: String,
    port: String,
    db_name: String,
    user: String,
    password: String,
}

impl Database {
    fn connection_string(&self) -> String {
        let url = &self.url;
        let port = &self.port;
        let db_name = &self.db_name;
        let user = &self.user;
        let pwd = &self.password;

        format!("postgres://{user}:{pwd}@{url}:{port}/{db_name}")
    }
}

impl Default for Database {
    fn default() -> Self {
        Database {
            url: "".to_string(),
            port: "5432".to_string(),
            db_name: "calliopsis".to_string(),
            user: "".to_string(),
            password: "".to_string(),
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "calliopsis=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    event!(Level::INFO, "Starting Calliopsis server");

    /* Get instance settings from config.toml */
    let config: Config = {
        /* The app can't run without this info, so may as well leave the errors as expects */
        let c = fs::read_to_string("config.toml").expect("Missing or unreadable config.toml");
        toml::from_str(&c).expect("Could not parse config.toml")
    };

    /* Set up Postgres sessions */
    event!(Level::INFO, "Connecting to database");
    let db_url = &config.database.connection_string();
    let pool = PgPool::connect(db_url)
        .await
        .expect("Could not connect to Postgres");
    let session_store = PostgresStore::new(pool);
    session_store.migrate().await.unwrap();

    /* Clean out expired sessions\
     * This and the shutdown signal handling below are taken from the tower-session-stores examples
     */
    let deletion_task = tokio::task::spawn(
        session_store
            .clone()
            .continuously_delete_expired(tokio::time::Duration::from_secs(60)),
    );

    let session_layer = SessionManagerLayer::new(session_store)
        .with_secure(false)
        .with_expiry(Expiry::OnInactivity(Duration::seconds(10)));

    // run it
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .unwrap();
    println!("listening on {}", listener.local_addr().unwrap());

    event!(Level::INFO, "Creating application");
    let _ = axum::serve(listener, create_app())
        .with_graceful_shutdown(shutdown_signal(deletion_task.abort_handle()))
        .await;

    deletion_task.await;
}

fn create_app() -> Router {
    Router::new().route("/", get(handler))
}

/* Abort the session deletion task */
async fn shutdown_signal(deletion_task_abort_handle: AbortHandle) {
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    tokio::select! {
        _ = ctrl_c => { deletion_task_abort_handle.abort() },
        _ = terminate => { deletion_task_abort_handle.abort() },
    }
}

async fn handler() -> Html<&'static str> {
    Html("<h1>Hello, World!</h1>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use http_body_util::BodyExt; // for `collect`
    //use serde_json::{Value, json};

    use tower::ServiceExt; // for `call`, `oneshot`, and `ready`

    #[tokio::test]
    async fn hello_world() {
        let app = create_app();

        // `Router` implements `tower::Service<Request<Body>>` so we can
        // call it like any tower service, no need to run an HTTP server.
        let response = app
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"<h1>Hello, World!</h1>");
    }

    #[tokio::test]
    async fn not_found() {
        let app = create_app();

        let response = app
            .oneshot(Request::get("/does-not-exist").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(body.is_empty());
    }
}
