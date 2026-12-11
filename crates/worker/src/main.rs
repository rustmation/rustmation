#[tokio::main]
async fn main() -> anyhow::Result<()> {
    rustmation_worker::cli().await
}
