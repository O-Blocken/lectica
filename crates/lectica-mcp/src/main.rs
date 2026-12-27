//! `lectica-mcp`: started by an AI app, which talks to it over stdin and stdout. See
//! `docs/MCP.md`. `LECTICA_DEMO=1` serves the demo cache, like the app.

use std::process::ExitCode;

use lectica_mcp::LecticaMcp;
use lectica_mcp::access::Paths;
use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> ExitCode {
    let demo = std::env::var("LECTICA_DEMO").is_ok_and(|value| value == "1");
    match serve(demo).await {
        Ok(()) => ExitCode::SUCCESS,
        // stdout belongs to the protocol.
        Err(error) => {
            eprintln!("lectica-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(demo: bool) -> Result<(), Box<dyn std::error::Error>> {
    let server = LecticaMcp::new(Paths::discover(demo)?);
    server
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
