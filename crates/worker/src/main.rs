#[tokio::main]
async fn main() -> anyhow::Result<()> {
    wormation_worker::cli().await
}
