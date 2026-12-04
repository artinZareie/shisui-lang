use tower_lsp::{LspService, Server};

use shisui::lsp::ShisuiBackend;

#[tokio::main]
async fn main() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    let (service, socket) = LspService::new(ShisuiBackend::new);
    Server::new(stdin, stdout, socket).serve(service).await;
}
