use zgame_aleo_server::{ServerConfig, serve};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,zgame_aleo_server=debug".into()),
        )
        .init();
    let config = ServerConfig::from_env().unwrap_or_else(|error| {
        eprintln!("zgame Aleo server configuration error: {error}");
        std::process::exit(2);
    });
    if let Err(error) = serve(config).await {
        eprintln!("zgame Aleo server stopped: {error}");
        std::process::exit(1);
    }
}
