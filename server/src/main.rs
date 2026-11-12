//! Application entry point for the Felrax server.

use felrax_server::{ServerConfig, run};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    run(ServerConfig::from_env()?).await
}
