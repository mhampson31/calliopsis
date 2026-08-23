use axum::{Router, response::Html, routing::get};
use serde::Deserialize;
use std::fs;
use toml::Table;
use tower_sessions::{Expiry, Session, SessionManagerLayer, session_store::ExpiredDeletion};
use tower_sessions_sqlx_store::{PostgresStore, sqlx::PgPool};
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
                .unwrap_or_else(|_| format!("{}=debug", env!("CARGO_CRATE_NAME")).into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    /* Get instance settings from config.toml */
    let config: Config = {
        /* The app can't run without this info, so may as well leave the errors as expects */
        let c = fs::read_to_string("config.toml").expect("Missing or unreadable config.toml");
        toml::from_str(&c).expect("Could not parse config.toml")
    };

    /* Set up Postgres sessions */

    let db_url = &config.database.connection_string();
    println!("{}", db_url);
    let pool = PgPool::connect(db_url).await.unwrap();
    let session_store = PostgresStore::new(pool);
    session_store.migrate().await.unwrap();

    let app = Router::new().route("/", get(handler));

    // run it
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .unwrap();
    println!("listening on {}", listener.local_addr().unwrap());
    let _ = axum::serve(listener, app).await;
}

async fn handler() -> Html<&'static str> {
    Html("<h1>Hello, World!</h1>")
}
