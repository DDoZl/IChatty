mod api;
mod app;
mod frontend;
mod storage;
mod tools;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    app::run().await
}
